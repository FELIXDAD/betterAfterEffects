// Foreground / background segmentation on a reduced grid of the layer
// ("cells"): local colour histograms of the current guess give every cell a
// likelihood, and a contrast-weighted total variation keeps the outline
// short and on the image's edges. The minimum is found with a primal-dual
// iteration from a coarse grid to the fine one.
struct Cut {
    // The image read; the flow fields' region and texels in `motion`.
    image: FxImage,
    // This grid's cells, and those of the finer or coarser one.
    size: vec2u, other: vec2u,
    // Histogram tiles, cells per tile, render pixels per cell.
    tiles: vec2u, tile: u32, step: f32,
    origin: vec2f, count: u32, axis: u32,
    // Smoothness, contrast falloff, colour weight, colour limit.
    gain: vec4f,
    // Histogram floor, stroke weight, how far a stroke reaches (render px). In
    // `favor` the box around the strokes (render px), and `gain` is smoothness,
    // contrast falloff, nothing and how far outside the box
    // it takes for the subject to be less likely (render px). In `prefer` the second is the pull of the outline that
    // arrives, the third how far from it (cells) the new one may be; in `vote`
    // and `judge` the last is how far (cells) the outline may be off; in
    // `enlarge` the last is the sharpness.
    votes: vec4f,
    // Linear light, on top of what is there; region corner in the last two
    // in `enlarge`.
    flags: vec4u,
}
struct Seed { ends: vec4f, radius: f32, mode: u32, spare: vec2f }

// Even slots are read, odd ones written (`Cutter::kernel`).
@group(0) @binding(0) var<uniform> u: Cut;
@group(0) @binding(1) var source: texture_2d<f32>;
@group(0) @binding(2) var<storage, read> picture: array<u32>;
@group(0) @binding(3) var<storage, read_write> picture_out: array<u32>;
@group(0) @binding(4) var<storage, read> seeds: array<Seed>;
@group(0) @binding(6) var<storage, read> marks: array<u32>;
@group(0) @binding(7) var<storage, read_write> marks_out: array<u32>;
@group(0) @binding(9) var<storage, read_write> total: array<atomic<u32>>;
@group(0) @binding(8) var<storage, read> contrast: array<u32>;
@group(0) @binding(5) var<storage, read_write> ballots: array<atomic<u32>>;
@group(0) @binding(10) var<storage, read> votes_in: array<u32>;
@group(0) @binding(11) var<storage, read_write> votes_out: array<u32>;
// Signed preference (negative: foreground) and edge weight.
@group(0) @binding(12) var<storage, read> cells: array<vec2f>;
@group(0) @binding(13) var<storage, read_write> cells_out: array<vec2f>;
// Extrapolated label, dual field, label (1: foreground); 4 x 16 float.
@group(0) @binding(14) var<storage, read> state: array<vec2u>;
@group(0) @binding(15) var<storage, read_write> state_out: array<vec2u>;
@group(0) @binding(16) var<storage, read> spans: array<u32>;
@group(0) @binding(17) var<storage, read_write> spans_out: array<u32>;
@group(0) @binding(18) var<storage, read> matte: array<u32>;
@group(0) @binding(19) var<storage, read_write> matte_out: array<u32>;
@group(0) @binding(20) var output: texture_storage_2d<WORKING_FORMAT, write>;
// Costs of both motions (2 x 16 float); subject cover by either motion and
// predicted distance (3 x 8 unorm), refine coverage (3 bits), brush (2).
@group(0) @binding(22) var<storage, read> forecast: array<vec2u>;
@group(0) @binding(23) var<storage, read_write> forecast_out: array<vec2u>;
@group(0) @binding(24) var<storage, read> other_state: array<vec2u>;
@group(0) @binding(29) var<storage, read_write> other_out: array<vec2u>;
@group(0) @binding(25) var<storage, read_write> links: array<atomic<u32>>;
@group(0) @binding(26) var<storage, read> other_picture: array<u32>;
@group(0) @binding(28) var<storage, read> flags: array<u32>;
// The cells' brightness, for the motion; also of the frame before.
@group(0) @binding(27) var<storage, read_write> luma_out: array<f32>;
@group(0) @binding(30) var<storage, read> luma: array<f32>;
@group(0) @binding(32) var<storage, read> other_luma: array<f32>;

const BINS: u32 = 12u;
const BIN_COUNT: u32 = 1728u;
// Cells the signed distance of a matte reaches.
const FAR: i32 = 16;
// Render-independent pixels a full matte step spans (see `resolve`).
const RANGE: f32 = 32.0;

const FOREGROUND: u32 = 1u;
const BACKGROUND: u32 = 2u;
const PAINTED: u32 = 3u;
const ERASED: u32 = 4u;
const REFINED: u32 = 5u;
const SMOOTHED: u32 = 6u;
const KIND: u32 = 7u;
const NEAR: u32 = 8u;

fn wide(v: vec2u) -> vec4f { return vec4f(unpack2x16float(v.x), unpack2x16float(v.y)); }
fn tight(v: vec4f) -> vec2u { return vec2u(pack2x16float(v.xy), pack2x16float(v.zw)); }

fn inside(p: vec2i) -> bool { return all(p >= vec2i(0)) && all(p < vec2i(u.size)); }
fn at(p: vec2i) -> u32 { return u32(p.y) * u.size.x + u32(p.x); }
fn held(p: vec2i) -> u32 { return at(clamp(p, vec2i(0), vec2i(u.size) - 1)); }

// The layer averaged over each cell.
@compute @workgroup_size(8, 8)
fn load(@builtin(global_invocation_id) id: vec3u) {
    if any(id.xy >= u.size) { return; }
    let n = i32(u.step);
    let corner = u.origin + vec2f(id.xy) * u.step + 0.5;
    var sum = vec4f(0.0);
    for (var j = 0; j < n; j++) {
        for (var i = 0; i < n; i++) {
            sum += fx_sample(source, u.image, corner + vec2f(vec2i(i, j)), false);
        }
    }
    luma_out[at(vec2i(id.xy))] = dot(sum.rgb, vec3f(0.299, 0.587, 0.114)) / f32(n * n);
    var rgb = clamp(sum.rgb / max(sum.a, 1e-4), vec3f(0.0), vec3f(1.0));
    if u.flags.x != 0u { rgb = pow(rgb, vec3f(1.0 / 2.2)); }
    picture_out[at(vec2i(id.xy))] = pack4x8unorm(vec4f(rgb, sum.a / f32(n * n)));
}

// Both frames' brightness as the flow takes it, with `tile` cells of nothing
// around the layer.
@compute @workgroup_size(8, 8)
fn pair(@builtin(global_invocation_id) id: vec3u) {
    let p = vec2i(id.xy) - i32(u.tile);
    var v = vec2f(0.0);
    if inside(p) { v = vec2f(other_luma[at(p)], luma[at(p)]); }
    textureStore(output, id.xy, vec4f(v, 0.0, 1.0));
}

@compute @workgroup_size(8, 8)
fn halve_picture(@builtin(global_invocation_id) id: vec3u) {
    if any(id.xy >= u.size) { return; }
    var sum = vec4f(0.0);
    for (var k = 0u; k < 4u; k++) {
        let q = min(2u * id.xy + vec2u(k & 1u, k >> 1u), u.other - 1u);
        sum += unpack4x8unorm(picture[q.y * u.other.x + q.x]);
    }
    picture_out[at(vec2i(id.xy))] = pack4x8unorm(sum * 0.25);
}

fn seed_distance(s: Seed, p: vec2f) -> f32 {
    let v = s.ends.zw - s.ends.xy;
    let c = s.ends.xy + v * clamp(dot(p - s.ends.xy, v) / max(dot(v, v), 1e-3), 0.0, 1.0);
    return distance(c, p);
}

fn seed_coverage(s: Seed, d: f32, step: f32) -> f32 {
    return 1.0 - smoothstep(-step, step, d - s.radius);
}

// What the strokes say about each cell; later strokes win. The refine-edge
// brush bounds the coverage carried from the frame before: a byte each for
// the lower and the upper bound.
@compute @workgroup_size(8, 8)
fn classify(@builtin(global_invocation_id) id: vec3u) {
    if any(id.xy >= u.size) { return; }
    let p = u.origin + (vec2f(id.xy) + 0.5) * u.step;
    var kind = 0u;
    var near = 1e6;
    var cover = vec2f(0.0, 1.0);
    for (var i = 0u; i < u.count; i++) {
        let s = seeds[i];
        let off = seed_distance(s, p);
        if s.mode == REFINED { cover = max(cover, vec2f(seed_coverage(s, off, u.step))); continue; }
        if s.mode == SMOOTHED { cover = min(cover, vec2f(1.0 - seed_coverage(s, off, u.step))); continue; }
        let d = off - max(s.radius, 0.5 * u.step);
        if s.mode == FOREGROUND { near = min(near, d); }
        if d <= 0.0 { kind = s.mode; }
    }
    let bounds = vec2u(round(cover * 255.0));
    marks_out[at(vec2i(id.xy))] = kind | select(0u, NEAR, near <= u.votes.z)
        | (bounds.x << 8u) | (bounds.y << 16u);
}

// The first guess: what is close to the foreground strokes; on top of the
// labels already there when `flags.y`.
@compute @workgroup_size(8, 8)
fn begin(@builtin(global_invocation_id) id: vec3u) {
    if any(id.xy >= u.size) { return; }
    let i = at(vec2i(id.xy));
    let m = marks[i];
    let kind = m & KIND;
    let there = u.flags.y != 0u && wide(state_out[i]).w > 0.5;
    let on = kind == FOREGROUND || (kind != BACKGROUND && ((m & NEAR) != 0u || there));
    let v = select(0.0, 1.0, on);
    state_out[i] = tight(vec4f(v, 0.0, 0.0, v));
}

fn color(p: vec2i) -> vec4f { return unpack4x8unorm(picture[at(p)]); }

fn steps_at(p: vec2i) -> vec2f {
    let c = color(p).rgb;
    var d = vec2f(0.0);
    if p.x + 1 < i32(u.size.x) { let v = (color(p + vec2i(1, 0)).rgb - c) * 255.0; d.x = dot(v, v); }
    if p.y + 1 < i32(u.size.y) { let v = (color(p + vec2i(0, 1)).rgb - c) * 255.0; d.y = dot(v, v); }
    return d;
}

// The image's mean squared contrast (a 64-bit sum).
@compute @workgroup_size(8, 8)
fn measure(@builtin(global_invocation_id) id: vec3u) {
    if any(id.xy >= u.size) { return; }
    let d = steps_at(vec2i(id.xy));
    let v = u32(round(d.x + d.y));
    if v == 0u { return; }
    let before = atomicAdd(&total[0], v);
    if before + v < before { atomicAdd(&total[1], 1u); }
}

fn mean_contrast() -> f32 {
    return (f32(contrast[0]) + f32(contrast[1]) * 4294967296.0) / (f32(u.size.x) * f32(u.size.y));
}

fn bin_of(rgb: vec3f) -> u32 {
    return dot(min(vec3u(rgb * f32(BINS)), vec3u(BINS - 1u)), vec3u(BINS * BINS, BINS, 1u));
}

// Whether the outline is not near: all around has the same label.
fn settled(p: vec2i) -> bool {
    let own = wide(state[at(p)]).w > 0.5;
    for (var k = 0; k < 12; k++) {
        let r = u.votes.w * select(0.6, 1.0, (k & 1) == 0);
        let a = f32(k) * 0.5235988;
        let q = held(p + vec2i(round(r * vec2f(cos(a), sin(a)))));
        if (wide(state[q]).w > 0.5) != own { return false; }
    }
    return true;
}

// `flags.y`: the strokes are not on this image. With `votes.w` what is near the
// outline, which may be on the wrong side, has no say.
@compute @workgroup_size(8, 8)
fn vote(@builtin(global_invocation_id) id: vec3u) {
    if any(id.xy >= u.size) { return; }
    let i = at(vec2i(id.xy));
    let c = unpack4x8unorm(picture[i]);
    if c.a < 0.5 { return; }
    let kind = select(marks[i] & KIND, 0u, u.flags.y != 0u);
    if kind == 0u && u.votes.w > 0.0 && !settled(vec2i(id.xy)) { return; }
    let on = kind == FOREGROUND || (kind != BACKGROUND && wide(state[i]).w > 0.5);
    let tile = id.xy / u.tile;
    let n = u.tiles.x * u.tiles.y * BIN_COUNT;
    let weight = select(1u, u32(u.votes.y), kind == FOREGROUND || kind == BACKGROUND);
    let slot = (tile.y * u.tiles.x + tile.x) * BIN_COUNT + bin_of(c.rgb);
    atomicAdd(&ballots[slot + select(n, 0u, on)], weight);
}

// One axis (three of colour, two of tiles) of the histograms' blur.
fn votes_at(i: u32) -> f32 {
    let v = votes_in[i];
    return select(bitcast<f32>(v), f32(v), u.axis == 0u);
}
@compute @workgroup_size(64)
fn smooth_votes(@builtin(global_invocation_id) id: vec3u) {
    let n = u.tiles.x * u.tiles.y * BIN_COUNT;
    if id.x >= 2u * n { return; }
    let strides = array<u32, 6>(1u, BINS, BINS * BINS, BIN_COUNT, BIN_COUNT * u.tiles.x, n);
    let stride = strides[u.axis];
    let length = strides[u.axis + 1u] / stride;
    let k = (id.x / stride) % length;
    var v = 0.46 * votes_at(id.x);
    if k > 0u { v += 0.27 * votes_at(id.x - stride); }
    if k + 1u < length { v += 0.27 * votes_at(id.x + stride); }
    votes_out[id.x] = bitcast<u32>(v);
}

fn ballots_at(tile: vec2u, bin: u32) -> vec2f {
    let t = min(tile, u.tiles - 1u);
    let i = (t.y * u.tiles.x + t.x) * BIN_COUNT + bin;
    return bitcast<vec2f>(vec2u(votes_in[i], votes_in[i + u.tiles.x * u.tiles.y * BIN_COUNT]));
}

// How much more a cell's colour belongs to the background around it.
fn color_preference(p: vec2i) -> f32 {
    let q = clamp((vec2f(p) + 0.5) / f32(u.tile) - 0.5, vec2f(0.0), vec2f(u.tiles - 1u));
    let t = vec2u(q);
    let f = fract(q);
    let bin = bin_of(color(p).rgb);
    let v = mix(
        mix(ballots_at(t, bin), ballots_at(t + vec2u(1u, 0u), bin), f.x),
        mix(ballots_at(t + vec2u(0u, 1u), bin), ballots_at(t + vec2u(1u, 1u), bin), f.x),
        f.y) + u.votes.x;
    return clamp(log(v.y / v.x), -u.gain.w, u.gain.w);
}

fn edge_weight(p: vec2i) -> f32 {
    let d = steps_at(p);
    return (exp(-u.gain.y / (mean_contrast() + 1.0) * max(d.x, d.y)) + 0.02) / 1.02;
}

// The colours of the subject and of everything else in the whole picture, for a
// matte from strokes: each a mixture of Gaussians, learnt from the labels. (The
// histograms above know what is where; a few strokes do not.)
const PARTS: u32 = 4u;
struct Part {
    // Cells, mean colour (0..255).
    mean: vec4f,
    // Inverse covariance: 00 01 02 11, then 12 22; logarithm of the density at
    // the mean; how much it spreads.
    inverse: vec4f, more: vec4f,
    // The direction it spreads most in, and the mean along it.
    axis: vec4f,
    // `divide`: the plane that cut it off another part, and which.
    plane: vec4f, parent: vec4f,
}
@group(0) @binding(33) var<storage, read_write> parts_out: array<Part>;
@group(0) @binding(34) var<storage, read> parts: array<Part>;
@group(0) @binding(35) var<storage, read_write> sums_out: array<f32>;
@group(0) @binding(36) var<storage, read> sums: array<f32>;
const NOTHING: f32 = -1e9;
// Cells along a block of `tally`, and its sums: cells, colour, its products.
const BLOCK: u32 = 16u;
const SUMS: u32 = 10u;
const ALL_SUMS: u32 = 80u;

fn log_density(p: Part, c: vec3f) -> f32 {
    let d = c - p.mean.yzw;
    let i = p.inverse;
    let q = d.x * (i.x * d.x + 2.0 * (i.y * d.y + i.z * d.z))
        + d.y * (i.w * d.y + 2.0 * p.more.x * d.z) + p.more.y * d.z * d.z;
    return p.more.z - 0.5 * q;
}

// The part a colour belongs to: with `axis` parts by the planes between them,
// afterwards the likeliest.
fn part_of(first: u32, c: vec3f) -> u32 {
    var best = 0u;
    if u.axis <= PARTS {
        for (var k = 1u; k < u.axis; k++) {
            let p = parts[first + k];
            if u32(p.parent.x) == best && dot(c, p.plane.xyz) > p.plane.w { best = k; }
        }
        return best;
    }
    var most = 2.0 * NOTHING;
    for (var k = 0u; k < PARTS; k++) {
        let v = log_density(parts[first + k], c);
        if v > most { most = v; best = k; }
    }
    return best;
}

@compute @workgroup_size(8, 8)
fn tally(@builtin(global_invocation_id) id: vec3u) {
    let corner = BLOCK * id.xy;
    if any(corner >= u.size) { return; }
    var all: array<f32, ALL_SUMS>;
    let end = min(corner + BLOCK, u.size);
    for (var y = corner.y; y < end.y; y++) {
        for (var x = corner.x; x < end.x; x++) {
            let i = y * u.size.x + x;
            let c = unpack4x8unorm(picture[i]);
            if c.a < 0.5 { continue; }
            let kind = marks[i] & KIND;
            let on = kind == FOREGROUND || (kind != BACKGROUND && wide(state[i]).w > 0.5);
            let first = select(PARTS, 0u, on);
            let rgb = c.rgb * 255.0;
            let o = (first + part_of(first, rgb)) * SUMS;
            let w = select(1.0, u.votes.y, kind == FOREGROUND || kind == BACKGROUND);
            all[o] += w;
            all[o + 1u] += w * rgb.x;
            all[o + 2u] += w * rgb.y;
            all[o + 3u] += w * rgb.z;
            all[o + 4u] += w * rgb.x * rgb.x;
            all[o + 5u] += w * rgb.x * rgb.y;
            all[o + 6u] += w * rgb.x * rgb.z;
            all[o + 7u] += w * rgb.y * rgb.y;
            all[o + 8u] += w * rgb.y * rgb.z;
            all[o + 9u] += w * rgb.z * rgb.z;
        }
    }
    let across = (u.size.x + BLOCK - 1u) / BLOCK;
    let o = (id.y * across + id.x) * ALL_SUMS;
    for (var k = 0u; k < ALL_SUMS; k++) { sums_out[o + k] = all[k]; }
}

@compute @workgroup_size(8)
fn fit(@builtin(global_invocation_id) id: vec3u) {
    if id.x >= 2u * PARTS { return; }
    let blocks = (u.size + BLOCK - 1u) / BLOCK;
    var n = 0.0;
    var m = vec3f(0.0);
    var a = vec3f(0.0);
    var b = vec3f(0.0);
    for (var t = 0u; t < blocks.x * blocks.y; t++) {
        let o = t * ALL_SUMS + id.x * SUMS;
        n += sums[o];
        m += vec3f(sums[o + 1u], sums[o + 2u], sums[o + 3u]);
        a += vec3f(sums[o + 4u], sums[o + 5u], sums[o + 6u]);
        b += vec3f(sums[o + 7u], sums[o + 8u], sums[o + 9u]);
    }
    if n < 4.0 {
        parts_out[id.x].mean = vec4f(0.0);
        parts_out[id.x].inverse = vec4f(0.0);
        parts_out[id.x].more = vec4f(0.0, 0.0, NOTHING, 0.0);
        parts_out[id.x].axis = vec4f(0.0);
        return;
    }
    m /= n;
    // Covariance (00 01 02 | 11 12 22); no part is narrower than a step of 8 bits.
    a = a / n - m.x * m + vec3f(1.0, 0.0, 0.0);
    b = b / n - vec3f(m.y * m.y, m.y * m.z, m.z * m.z) + vec3f(1.0, 0.0, 1.0);
    let c0 = vec3f(b.x * b.z - b.y * b.y, a.z * b.y - a.y * b.z, a.y * b.y - a.z * b.x);
    let det = max(dot(a, c0), 1e-3);
    let c1 = vec3f(a.x * b.z - a.z * a.z, a.y * a.z - a.x * b.y, a.x * b.x - a.y * a.y);
    var v = select(select(vec3f(a.z, b.y, b.z), vec3f(a.y, b.x, b.y), b.x > b.z), a,
        a.x > max(b.x, b.z));
    for (var k = 0; k < 16; k++) {
        v = normalize(v);
        v = vec3f(dot(a, v), dot(vec3f(a.y, b.x, b.y), v), dot(vec3f(a.z, b.y, b.z), v));
    }
    let spread = length(v);
    v /= spread;
    parts_out[id.x].mean = vec4f(n, m);
    parts_out[id.x].inverse = vec4f(c0, c1.x) / det;
    parts_out[id.x].more = vec4f(c1.yz / det, log(n) - 0.5 * log(det), spread * n);
    parts_out[id.x].axis = vec4f(v, dot(v, m));
}

// Cuts the part that spreads most in two, at its mean.
@compute @workgroup_size(2)
fn divide(@builtin(global_invocation_id) id: vec3u) {
    if id.x >= 2u { return; }
    let first = id.x * PARTS;
    var widest = 0u;
    for (var k = 1u; k < u.axis; k++) {
        if parts_out[first + k].more.w > parts_out[first + widest].more.w { widest = k; }
    }
    let axis = parts_out[first + widest].axis;
    parts_out[first + u.axis].plane = axis;
    parts_out[first + u.axis].parent = vec4f(f32(widest), 0.0, 0.0, 0.0);
}

fn log_mixture(first: u32, c: vec3f) -> f32 {
    var each: array<f32, PARTS>;
    var most = 2.0 * NOTHING;
    var cells = 0.0;
    for (var k = 0u; k < PARTS; k++) {
        each[k] = log_density(parts[first + k], c);
        most = max(most, each[k]);
        cells += parts[first + k].mean.x;
    }
    var sum = 0.0;
    for (var k = 0u; k < PARTS; k++) { sum += exp(each[k] - most); }
    return max(most + log(sum), NOTHING) - log(max(cells, 1.0));
}

// How much more a cell's colour belongs to what is not the subject.
fn color_of_all(p: vec2i) -> f32 {
    let c = color(p).rgb * 255.0;
    // (What neither side has the colours of is left to the edges.)
    let least = -28.0;
    let subject = log_mixture(0u, c);
    if subject < least { return clamp(log_mixture(PARTS, c) - least, 0.0, 10.0); }
    return clamp(max(log_mixture(PARTS, c), least) - subject, -10.0, 10.0);
}

@compute @workgroup_size(8, 8)
fn favor(@builtin(global_invocation_id) id: vec3u) {
    if any(id.xy >= u.size) { return; }
    let p = vec2i(id.xy);
    let i = at(p);
    let kind = marks[i] & KIND;
    var f = color_of_all(p);
    let q = u.origin + (vec2f(id.xy) + 0.5) * u.step;
    let off = max(u.votes.xy - q, q - u.votes.zw);
    let far = max(off.x, off.y) / u.gain.w;
    if far > 0.0 { f += 1.0 + 2.0 * far; }
    f = clamp(f / u.gain.x, -3.0, 3.0);
    if kind == FOREGROUND { f = -3.0; }
    if kind == BACKGROUND { f = 3.0; }
    cells_out[i] = vec2f(f, edge_weight(p));
}

@compute @workgroup_size(8, 8)
fn weigh(@builtin(global_invocation_id) id: vec3u) {
    if any(id.xy >= u.size) { return; }
    let p = vec2i(id.xy);
    let i = at(p);
    let kind = marks[i] & KIND;
    var f = clamp(u.gain.z * color_preference(p) / (1.02 * u.gain.x), -3.0, 3.0);
    if kind == FOREGROUND { f = -3.0; }
    if kind == BACKGROUND { f = 3.0; }
    cells_out[i] = vec2f(f, edge_weight(p));
}

// The colours of the whole picture tell the subject from most, but not where they
// are behind it as well: hair before a dark coat somewhere. Along the outline the
// colours next to it on both sides say where it ends; the rest stays as it is.
@compute @workgroup_size(8, 8)
fn judge(@builtin(global_invocation_id) id: vec3u) {
    if any(id.xy >= u.size) { return; }
    let p = vec2i(id.xy);
    let i = at(p);
    let kind = marks[i] & KIND;
    var f = select(3.0, -3.0, wide(state[i]).w > 0.5);
    if !settled(p) { f = clamp(color_preference(p) + color_of_all(p) / 6.0, -3.0, 3.0); }
    if kind == FOREGROUND { f = -3.0; }
    if kind == BACKGROUND { f = 3.0; }
    cells_out[i] = vec2f(f, edge_weight(p));
}

// The problem on a grid of half the size.
@compute @workgroup_size(8, 8)
fn coarsen(@builtin(global_invocation_id) id: vec3u) {
    if any(id.xy >= u.size) { return; }
    var sum = vec3f(0.0);
    for (var k = 0u; k < 4u; k++) {
        let q = min(2u * id.xy + vec2u(k & 1u, k >> 1u), u.other - 1u);
        let i = q.y * u.other.x + q.x;
        sum += vec3f(cells[i], wide(state[i]).w);
    }
    let i = at(vec2i(id.xy));
    cells_out[i] = sum.xy * vec2f(0.5, 0.25);
    let v = sum.z * 0.25;
    state_out[i] = tight(vec4f(v, 0.0, 0.0, v));
}

// The coarser grid's answer as the start of this one.
fn coarse_label(p: vec2i) -> f32 {
    let q = clamp(p, vec2i(0), vec2i(u.other) - 1);
    return wide(state[u32(q.y) * u.other.x + u32(q.x)]).w;
}
@compute @workgroup_size(8, 8)
fn refine(@builtin(global_invocation_id) id: vec3u) {
    if any(id.xy >= u.size) { return; }
    let q = (vec2f(id.xy) + 0.5) * 0.5 - 0.5;
    let c = vec2i(floor(q));
    let f = fract(q);
    let v = mix(
        mix(coarse_label(c), coarse_label(c + vec2i(1, 0)), f.x),
        mix(coarse_label(c + vec2i(0, 1)), coarse_label(c + vec2i(1, 1)), f.x),
        f.y);
    state_out[at(vec2i(id.xy))] = tight(vec4f(v, 0.0, 0.0, v));
}

// The dual field at `p` after its ascent step.
fn dual(p: vec2i) -> vec2f {
    let i = at(p);
    let s = wide(state[i]);
    var d = s.yz;
    if p.x + 1 < i32(u.size.x) { d.x += 0.35 * (wide(state[i + 1u]).x - s.x); }
    if p.y + 1 < i32(u.size.y) { d.y += 0.35 * (wide(state[i + u.size.x]).x - s.x); }
    return d / max(1.0, length(d) / max(cells[i].y, 1e-6));
}
// Squares of 8 x 8 cells with anything still to settle: all others are sure
// of their side, have the label for it and so have the cells around them.
@compute @workgroup_size(8, 8)
fn rouse(@builtin(global_invocation_id) id: vec3u) {
    if any(8u * id.xy >= u.size) { return; }
    let corner = 8 * vec2i(id.xy);
    let side = cells[at(corner)].x;
    var busy = abs(side) < 2.99;
    for (var j = -1; j <= 8 && !busy; j++) {
        for (var i = -1; i <= 8; i++) {
            let k = held(corner + vec2i(i, j));
            let settled = vec4f(select(0.0, 1.0, side < 0.0), 0.0, 0.0, select(0.0, 1.0, side < 0.0));
            busy |= cells[k].x * sign(side) < 2.99 || any(wide(state[k]) != settled)
                || any(state[k] != other_state[k]);
        }
    }
    spans_out[square(8u * id.xy)] = u32(busy);
}
// `flags.y`: only the squares of `rouse`.
@compute @workgroup_size(8, 8)
fn iterate(@builtin(global_invocation_id) id: vec3u) {
    if any(id.xy >= u.size) { return; }
    if u.flags.y != 0u && flags[square(id.xy)] == 0u { return; }
    let p = vec2i(id.xy);
    let i = at(p);
    let d = dual(p);
    var divergence = d.x + d.y;
    if p.x > 0 { divergence -= dual(p - vec2i(1, 0)).x; }
    if p.y > 0 { divergence -= dual(p - vec2i(0, 1)).y; }
    let old = wide(state[i]).w;
    let label = clamp(old + 0.35 * (divergence - cells[i].x), 0.0, 1.0);
    state_out[i] = tight(vec4f(2.0 * label - old, d, label));
}

// Parts of the matte no foreground stroke touches are look-alikes of the
// subject: they go. With a frame before (`flags.y`), those stay that a stroke
// came along with, or that are large. A union-find over the labelled cells,
// each linked to a lower one.
const NONE: u32 = 0xffffffffu;
// Cells from the outline a part reaches in without a stroke.
const LARGE: f32 = 10.0;
fn root(start: u32) -> u32 {
    var i = start;
    for (var k = 0; k < 4096; k++) {
        let next = atomicLoad(&links[i]);
        if next == i || next == NONE { break; }
        i = next;
    }
    return i;
}
@compute @workgroup_size(8, 8)
fn link(@builtin(global_invocation_id) id: vec3u) {
    if any(id.xy >= u.size) { return; }
    let i = at(vec2i(id.xy));
    // Along the row at once: most links are there.
    var first = NONE;
    if wide(state[i]).w > 0.5 {
        first = i;
        for (var k = 1u; k <= (id.x & 7u); k++) {
            if wide(state[i - k]).w <= 0.5 { break; }
            first = i - k;
        }
    }
    atomicStore(&links[i], first);
    atomicStore(&ballots[i], 0u);
}
fn unite(a: u32, b: u32) {
    var x = root(a);
    var y = root(b);
    for (var k = 0; k < 4096 && x != y; k++) {
        let low = min(x, y);
        let high = max(x, y);
        let old = atomicMin(&links[high], low);
        if old == high { return; }
        // It was linked meanwhile: that one joins too.
        x = root(old);
        y = root(low);
    }
}
@compute @workgroup_size(8, 8)
fn join(@builtin(global_invocation_id) id: vec3u) {
    if any(id.xy >= u.size) { return; }
    let i = at(vec2i(id.xy));
    if atomicLoad(&links[i]) == NONE { return; }
    if (id.x & 7u) == 0u && id.x > 0u && atomicLoad(&links[i - 1u]) != NONE { unite(i, i - 1u); }
    if id.y > 0u && atomicLoad(&links[i - u.size.x]) != NONE { unite(i, i - u.size.x); }
}
@compute @workgroup_size(8, 8)
fn claim(@builtin(global_invocation_id) id: vec3u) {
    if any(id.xy >= u.size) { return; }
    let i = at(vec2i(id.xy));
    if atomicLoad(&links[i]) == NONE { return; }
    let kind = marks[i] & KIND;
    // (`flags.z`: any stroke, `differ`.)
    var sure = kind == FOREGROUND || kind == PAINTED || (u.flags.z != 0u && kind != 0u);
    if u.flags.y != 0u {
        let f = forecast[i].y;
        sure |= ((f >> 30u) & 1u) != 0u || arrived(f) > LARGE;
    }
    if sure { atomicStore(&ballots[root(i)], 1u); }
}
@compute @workgroup_size(8, 8)
fn prune(@builtin(global_invocation_id) id: vec3u) {
    if any(id.xy >= u.size) { return; }
    let i = at(vec2i(id.xy));
    if atomicLoad(&links[i]) != NONE && atomicLoad(&ballots[root(i)]) == 0u {
        state_out[i] = vec2u(0u);
    }
}

// A correction changes what its strokes touch. The labels without it are held;
// then the strokes and what has other labels, thin parts left out, is linked
// (`link`, `join` and `claim`), and where no stroke is part of it the labels
// held come back.
@compute @workgroup_size(8, 8)
fn hold(@builtin(global_invocation_id) id: vec3u) {
    if any(id.xy >= u.size) { return; }
    let i = at(vec2i(id.xy));
    picture_out[i] = u32(wide(state[i]).w > 0.5);
}
fn changed(i: u32) -> bool { return (wide(state[i]).w > 0.5) != (other_picture[i] != 0u); }
@compute @workgroup_size(8, 8)
fn differ(@builtin(global_invocation_id) id: vec3u) {
    if any(id.xy >= u.size) { return; }
    let p = vec2i(id.xy);
    var whole = true;
    for (var k = 0; k < 9; k++) { whole &= changed(held(p + vec2i(k % 3, k / 3) - 1)); }
    let i = at(p);
    let on = whole || (marks[i] & KIND) != 0u;
    state_out[i] = tight(vec4f(0.0, 0.0, 0.0, select(0.0, 1.0, on)));
}
@compute @workgroup_size(8, 8)
fn mend(@builtin(global_invocation_id) id: vec3u) {
    if any(id.xy >= u.size) { return; }
    let p = vec2i(id.xy);
    let i = at(p);
    let old = f32(other_picture[i]);
    if (wide(state_out[i]).w > 0.5) == (old > 0.5) { return; }
    for (var k = 0; k < 25; k++) {
        let j = held(p + vec2i(k % 5, k / 5) - 2);
        if atomicLoad(&links[j]) != NONE && atomicLoad(&ballots[root(j)]) != 0u { return; }
    }
    state_out[i] = tight(vec4f(old, 0.0, 0.0, old));
}

// Signed distance to the outline, cells, positive inside: first along the
// rows (to the nearest cell of the other side), then the columns.
@compute @workgroup_size(8, 8)
fn row_distance(@builtin(global_invocation_id) id: vec3u) {
    if any(id.xy >= u.size) { return; }
    let p = vec2i(id.xy);
    let i = at(p);
    let own = labelled(p);
    var d = FAR + 1;
    let last = select(FAR, 0, lone(p));
    for (var k = 1; k <= last; k++) {
        if (p.x + k < i32(u.size.x) && labelled(p + vec2i(k, 0)) != own)
            || (p.x - k >= 0 && labelled(p - vec2i(k, 0)) != own) {
            d = k;
            break;
        }
    }
    spans_out[i] = u32(d) | select(0u, 256u, own);
}
// Whether a square of 8 x 8 cells is all subject (1), all background (0) or
// has an outline in it (2).
@compute @workgroup_size(8, 8)
fn part(@builtin(global_invocation_id) id: vec3u) {
    let corner = 8 * vec2i(id.xy);
    if any(corner >= vec2i(u.size)) { return; }
    let own = labelled(corner);
    var both = false;
    for (var k = 1; k < 64; k++) {
        both |= labelled(min(corner + vec2i(k & 7, k >> 3u), vec2i(u.size) - 1)) != own;
    }
    spans_out[square(8u * id.xy)] = select(u32(own), 2u, both);
}
// Whether there is an outline within FAR of a square: in it or in the two
// next to it each way.
@compute @workgroup_size(8, 8)
fn alone(@builtin(global_invocation_id) id: vec3u) {
    let corner = 8 * vec2i(id.xy);
    if any(corner >= vec2i(u.size)) { return; }
    let own = flags[square(vec2u(corner))];
    var near = own == 2u;
    for (var j = -FAR; j <= FAR; j += 8) {
        for (var i = -FAR; i <= FAR; i += 8) {
            let q = clamp(corner + vec2i(i, j), vec2i(0), vec2i(u.size) - 1);
            near |= flags[square(vec2u(q))] != own;
        }
    }
    spans_out[square(vec2u(corner))] = u32(near);
}
fn lone(p: vec2i) -> bool { return flags[square(vec2u(p))] == 0u; }
// The strokes are part of the matte.
fn labelled(p: vec2i) -> bool {
    let i = at(p);
    let kind = marks[i] & KIND;
    if kind == 0u { return wide(state[i]).w > 0.5; }
    return kind == FOREGROUND || kind == PAINTED;
}
fn signed_distance(p: vec2i) -> f32 {
    let own = spans[at(p)] & 256u;
    var best = f32(FAR * FAR);
    let last = select(FAR, -FAR - 1, lone(p));
    for (var k = -FAR; k <= last; k++) {
        let q = p + vec2i(0, k);
        if !inside(q) || f32(k * k) >= best { continue; }
        let s = spans[at(q)];
        // Another side's cell in that row is itself the nearest there.
        let across = select(f32(s & 255u), 0.0, (s & 256u) != own);
        best = min(best, f32(k * k) + across * across);
    }
    return (sqrt(best) - 0.5) * select(-1.0, 1.0, own != 0u);
}

// A kept cell has 16 bits: signed distance (7), the distance predicted from
// the frame before (4), refine coverage (3), stroke (2: painted 1, erased 2,
// foreground 3).
fn keep(i: u32) -> u32 {
    if i >= u.size.x * u.size.y { return 0u; }
    let d = signed_distance(vec2i(vec2u(i % u.size.x, i / u.size.x)));
    var expected = d;
    var cover = 0.0;
    var brush = 0u;
    if u.flags.y != 0u {
        let f = forecast[i].y;
        expected = arrived(f);
        cover = f32((f >> 24u) & 7u) / 7.0;
        brush = f >> 30u;
    }
    let m = marks[i];
    cover = clamp(cover, f32((m >> 8u) & 255u) / 255.0, f32((m >> 16u) & 255u) / 255.0);
    let kind = m & KIND;
    if kind != 0u { brush = select(select(0u, 3u, kind == FOREGROUND), kind - 2u, kind >= PAINTED); }
    let near = u32(round(clamp(d / f32(2 * FAR) + 0.5, 0.0, 1.0) * 126.0));
    let then = u32(round(clamp(expected / 8.0 + 0.5, 0.0, 1.0) * 14.0));
    return near | (then << 7u) | (u32(round(cover * 7.0)) << 11u) | (brush << 14u);
}
@compute @workgroup_size(64)
fn column_distance(@builtin(global_invocation_id) id: vec3u) {
    if 2u * id.x >= u.size.x * u.size.y { return; }
    matte_out[id.x] = keep(2u * id.x) | (keep(2u * id.x + 1u) << 16u);
}
fn kept_bits(i: u32) -> u32 { return matte[i >> 1u] >> (16u * (i & 1u)); }
fn kept_distance(i: u32) -> f32 {
    return (f32(kept_bits(i) & 127u) / 126.0 - 0.5) * f32(2 * FAR);
}
// Distance (cells), refine coverage, predicted distance (cells).
fn kept(i: u32) -> vec3f {
    let v = kept_bits(i);
    return vec3f(kept_distance(i), f32((v >> 11u) & 7u) / 7.0,
        (f32((v >> 7u) & 15u) / 14.0 - 0.5) * 8.0);
}

// The square of 8 x 8 cells one is in.
fn square(p: vec2u) -> u32 { return (p.y / 8u) * ((u.size.x + 7u) / 8u) + p.x / 8u; }

// Whether a square's cells and those around it differ: elsewhere the matte
// needs no look at the image.
@compute @workgroup_size(8, 8)
fn vary(@builtin(global_invocation_id) id: vec3u) {
    let corner = 8 * vec2i(id.xy);
    if any(corner >= vec2i(u.size)) { return; }
    let own = kept_bits(at(corner)) & 0xffffu;
    var differ = 0u;
    for (var j = -2; j < 10; j++) {
        for (var i = -2; i < 10; i++) {
            differ |= (kept_bits(held(corner + vec2i(i, j))) & 0xffffu) ^ own;
        }
    }
    spans_out[square(8u * id.xy)] = differ;
}

// The matte on the render grid: the cells' distance to the outline, averaged
// over those with this pixel's colour, so that the outline follows the image
// between cells. Red is the signed distance over RANGE layer pixels around
// one half, green the refine-edge coverage, blue the predicted distance.
@compute @workgroup_size(8, 8)
fn enlarge(@builtin(global_invocation_id) id: vec3u) {
    let pixel = u.flags.zw + id.xy;
    let p = vec2f(bitcast<vec2i>(pixel)) + 0.5;
    let q = (p - u.origin) / u.step - 0.5;
    let c = vec2i(round(q));
    var v = kept(held(c));
    if flags[square(vec2u(clamp(c, vec2i(0), vec2i(u.size) - 1)))] != 0u {
        var rgb = clamp(fx_sample(source, u.image, p, true).rgb, vec3f(0.0), vec3f(1.0));
        if u.flags.x != 0u { rgb = pow(rgb, vec3f(1.0 / 2.2)); }
        var sum = vec3f(0.0);
        var weight = 0.0;
        for (var j = -2; j <= 2; j++) {
            for (var i = -2; i <= 2; i++) {
                let cell = held(c + vec2i(i, j));
                let away = vec2f(c + vec2i(i, j)) - q;
                let delta = unpack4x8unorm(picture[cell]).rgb - rgb;
                let w = exp(-0.5 * dot(away, away) * u.votes.w - dot(delta, delta) * u.gain.x) + 1e-6;
                sum += w * kept(cell);
                weight += w;
            }
        }
        v = sum / weight;
    }
    // Cells to layer pixels.
    let scale = u.gain.y / RANGE;
    var red = v.x * scale;
    var blue = v.z * scale;
    var cover = v.y;
    // This frame's own strokes are exact.
    for (var i = 0u; i < u.count; i++) {
        let s = seeds[i];
        let off = seed_distance(s, p);
        if s.mode == REFINED { cover = max(cover, seed_coverage(s, off, 1.0)); continue; }
        if s.mode == SMOOTHED { cover = min(cover, 1.0 - seed_coverage(s, off, 1.0)); continue; }
        let d = (s.radius - off) * u.gain.y / (u.step * RANGE);
        if s.mode == PAINTED || s.mode == FOREGROUND { red = max(red, d); blue = max(blue, d); }
        else { red = min(red, -d); blue = min(blue, -d); }
    }
    textureStore(output, id.xy, vec4f(clamp(vec3f(red + 0.5, cover, blue + 0.5), vec3f(0.0), vec3f(1.0)), 1.0));
}

// --- One frame on -------------------------------------------------------
// The subject and what is behind it move apart. Each gets a motion field of
// its own from the flow between the two frames, carried under and around the
// other; every cell then takes the side whose motion explains it better,
// close to where the outline of the frame before arrives.

fn arrived(f: u32) -> f32 { return (f32((f >> 16u) & 255u) / 254.0 - 0.5) * f32(2 * FAR); }
fn recalled(i: u32) -> f32 { return clamp(kept_distance(i) + 0.5, 0.0, 1.0); }

// Where the outline may go, in squares of 8 x 8 cells: the motion has to be
// exact there. (Every other cell of the square and of what is around it: the
// distance changes by one a cell.)
@compute @workgroup_size(8, 8)
fn fringe(@builtin(global_invocation_id) id: vec3u) {
    let corner = 8 * vec2i(id.xy) - 4;
    var near = false;
    for (var j = 0; j < 8; j++) {
        for (var i = 0; i < 8; i++) {
            near |= abs(kept_distance(held(corner + 2 * vec2i(i, j)))) < u.votes.z;
        }
    }
    textureStore(output, id.xy, vec4f(select(0.0, 1.0, near)));
}

// The labels of the frame before, for its colours.
@compute @workgroup_size(8, 8)
fn recall(@builtin(global_invocation_id) id: vec3u) {
    if any(id.xy >= u.size) { return; }
    let i = at(vec2i(id.xy));
    let v = recalled(i);
    state_out[i] = tight(vec4f(v, 0.0, 0.0, v));
}

// The flow at `q` (cells), in cells; `way` 1: the way back, right of the other.
fn motion(q: vec2f, way: i32) -> vec2f {
    let p = u.origin + (q + 0.5) * u.step;
    let size = vec2i(u.image.size);
    return flow_at_in(source, (p - u.image.origin) * u.image.scale, vec2i(way * size.x, 0), size) / u.step;
}

// Either side's motion where it is sure: both flows agree and the cell is well
// inside. In `state` the subject's, in `other_state` the background's.
@compute @workgroup_size(8, 8)
fn separate(@builtin(global_invocation_id) id: vec3u) {
    if any(id.xy >= u.size) { return; }
    let i = at(vec2i(id.xy));
    let q = vec2f(id.xy);
    let there = motion(q, 0);
    let back = motion(q + there, 1);
    let off = abs(there + back);
    let d = kept_distance(i) * 0.5;
    let sure = exp(-(off.x + off.y) / 1.5);
    let w = sure * clamp(vec2f(d, -d), vec2f(0.0), vec2f(1.0));
    state_out[i] = tight(vec4f(there * w.x, w.x, 0.0));
    other_out[i] = tight(vec4f(there * w.y, w.y, 0.0));
}

// Push: weighted motion on half the grid; plain on the last (`flags.y`).
@compute @workgroup_size(8, 8)
fn gather(@builtin(global_invocation_id) id: vec3u) {
    if any(id.xy >= u.size) { return; }
    var tap = array<f32, 4>(0.125, 0.375, 0.375, 0.125);
    var sum = vec3f(0.0);
    var other = vec3f(0.0);
    for (var j = 0; j < 4; j++) {
        for (var i = 0; i < 4; i++) {
            let q = 2 * vec2i(id.xy) + vec2i(i, j) - 1;
            if any(q < vec2i(0)) || any(q >= vec2i(u.other)) { continue; }
            let k = u32(q.y) * u.other.x + u32(q.x);
            sum += tap[i] * tap[j] * wide(state[k]).xyz;
            other += tap[i] * tap[j] * wide(other_state[k]).xyz;
        }
    }
    if u.flags.y != 0u {
        sum = vec3f(sum.xy / max(sum.z, 1e-6), sum.z);
        other = vec3f(other.xy / max(other.z, 1e-6), other.z);
    }
    let i = at(vec2i(id.xy));
    state_out[i] = tight(vec4f(sum, 0.0));
    other_out[i] = tight(vec4f(other, 0.0));
}

// Both motions.
fn coarse_motion(p: vec2i) -> vec4f {
    let q = clamp(p, vec2i(0), vec2i(u.other) - 1);
    let i = u32(q.y) * u.other.x + u32(q.x);
    return vec4f(unpack2x16float(state[i].x), unpack2x16float(other_state[i].x));
}
// Pull: the coarser motion where this grid has none.
@compute @workgroup_size(8, 8)
fn spread(@builtin(global_invocation_id) id: vec3u) {
    if any(id.xy >= u.size) { return; }
    let i = at(vec2i(id.xy));
    let own = wide(state_out[i]).xyz;
    let other = wide(other_out[i]).xyz;
    let q = (vec2f(id.xy) + 0.5) * 0.5 - 0.5;
    let c = vec2i(floor(q));
    let f = fract(q);
    let up = mix(
        mix(coarse_motion(c), coarse_motion(c + vec2i(1, 0)), f.x),
        mix(coarse_motion(c + vec2i(0, 1)), coarse_motion(c + vec2i(1, 1)), f.x),
        f.y);
    state_out[i] = tight(vec4f((own.xy + up.xy * 0.02) / (own.z + 0.02), own.z, 0.0));
    other_out[i] = tight(vec4f((other.xy + up.zw * 0.02) / (other.z + 0.02), other.z, 0.0));
}

struct Mix { at: array<u32, 4>, weight: array<f32, 4> }
fn around(q: vec2f) -> Mix {
    let c = vec2i(floor(q));
    let f = fract(q);
    return Mix(
        array<u32, 4>(held(c), held(c + vec2i(1, 0)), held(c + vec2i(0, 1)), held(c + vec2i(1, 1))),
        array<f32, 4>((1.0 - f.x) * (1.0 - f.y), f.x * (1.0 - f.y), (1.0 - f.x) * f.y, f.x * f.y));
}

// Where a cell was: its layer's motion, followed back from here.
@compute @workgroup_size(8, 8)
fn predict(@builtin(global_invocation_id) id: vec3u) {
    if any(id.xy >= u.size) { return; }
    let q = vec2f(id.xy);
    let i = at(vec2i(id.xy));
    let here = unpack4x8unorm(picture[i]).rgb;
    var costs = vec2f(0.0);
    var cover = vec2f(0.0);
    var arrives = 0.0;
    var refined = 0.0;
    var brush = 0u;
    for (var side = 0; side < 2; side++) {
        let start = around(q - select(wide(state[i]).xy, wide(other_state[i]).xy, side == 1));
        var v = vec2f(0.0);
        for (var k = 0; k < 4; k++) {
            v += start.weight[k] * select(wide(state[start.at[k]]).xy, wide(other_state[start.at[k]]).xy, side == 1);
        }
        let there = around(q - v);
        var rgb = vec3f(0.0);
        var part = 0.0;
        for (var k = 0; k < 4; k++) {
            let w = there.weight[k];
            let j = there.at[k];
            let m = kept(j);
            rgb += w * unpack4x8unorm(other_picture[j]).rgb;
            part += w * clamp(m.x + 0.5, 0.0, 1.0);
            if side == 0 { arrives += w * m.x; refined += w * m.y; }
        }
        // A stroke goes with its side, as long as it looks the same.
        let nearest = (kept_bits(held(vec2i(round(q - v)))) >> 14u) & 3u;
        let off = abs(rgb - here) * 85.0;
        let cost = off.x + off.y + off.z;
        if side == 0 { costs.x = cost; cover.x = part; }
        else { costs.y = cost; cover.y = part; }
        if nearest != 0u && (nearest == 2u) == (side == 1) && cost < 24.0 { brush = nearest; }
    }
    let far = u32(round(clamp(arrives / f32(2 * FAR) + 0.5, 0.0, 1.0) * 254.0));
    let bits = vec2u(round(cover * 255.0));
    forecast_out[i] = vec2u(pack2x16float(costs), bits.x | (bits.y << 8u) | (far << 16u)
        | (u32(round(refined * 7.0)) << 24u) | (brush << 30u));
}

const BELL = array<f32, 5>(0.2682, 0.2148, 0.1103, 0.0363, 0.0077);
// The costs averaged along the rows; `prefer` does the columns.
@compute @workgroup_size(8, 8)
fn soften(@builtin(global_invocation_id) id: vec3u) {
    if any(id.xy >= u.size) { return; }
    let p = vec2i(id.xy);
    var bell = BELL;
    var sum = vec2f(0.0);
    for (var k = -4; k <= 4; k++) {
        sum += bell[abs(k)] * unpack2x16float(forecast[held(p + vec2i(k, 0))].x);
    }
    spans_out[at(p)] = pack2x16float(sum);
}

@compute @workgroup_size(8, 8)
fn prefer(@builtin(global_invocation_id) id: vec3u) {
    if any(id.xy >= u.size) { return; }
    let p = vec2i(id.xy);
    let i = at(p);
    var bell = BELL;
    var costs = vec2f(0.0);
    for (var k = -4; k <= 4; k++) {
        costs += bell[abs(k)] * unpack2x16float(spans[held(p + vec2i(0, k))]);
    }
    costs = min(costs, vec2f(40.0));
    let f = forecast[i].y;
    let cover = unpack4x8unorm(f).xy;
    // A cell neither motion brings anything to: the dearer explanation.
    let subject = mix(20.0, costs.x, cover.x);
    let behind = mix(costs.y, 10.0, cover.y);
    let d = arrived(f);
    var v = -3.0 * sign(d);
    // By the colours next to it in the frame before, and those of the whole
    // frame of the strokes.
    if abs(d) <= u.votes.z {
        v = clamp((subject - behind) / 5.0, -3.0, 3.0) - clamp(d, -12.0, 12.0) * u.votes.y
            + u.gain.z * color_preference(p) + color_of_all(p);
        v = clamp(v / (1.02 * u.gain.x), -3.0, 3.0);
    }
    let kind = marks[i] & KIND;
    if kind == FOREGROUND || (kind == 0u && (f >> 30u) == 1u) { v = -3.0; }
    if kind == BACKGROUND || (kind == 0u && (f >> 30u) == 2u) { v = 3.0; }
    cells_out[i] = vec2f(v, edge_weight(p));
    let on = select(0.0, 1.0, d > 0.0);
    state_out[i] = tight(vec4f(on, 0.0, 0.0, on));
}
