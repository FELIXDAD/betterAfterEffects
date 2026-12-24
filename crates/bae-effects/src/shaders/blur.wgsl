// Blur kernels shared by Gaussian Blur, Fast Box Blur, Glow, Drop Shadow and
// Fill (feather). All images are premultiplied working-format textures; every
// coordinate below is in the image space of the call (render pixels for the
// effect input/output, level texels for pyramid levels), and each texture's
// texel (0, 0) sits at its `*_origin`.
//
// Addressing (`clamp_mode`): 0 = transparent outside `src_rect` (AE default),
// 1 = clamp to `src_rect` (AE "Repeat Edge Pixels"), 2 = the average of the
// samples inside `src_rect` only (Fast Box Blur's "Repeat Edge Pixels"; box
// passes only).
//
// Linear light (`load_gamma`, `store_gamma`; 1 = off): the first step raises
// the straight colour of what it reads to `load_gamma`, the last step writes
// its result raised to `store_gamma` (AE's Gaussian Blur blurs in linear light
// in non-linear projects).
//
// What an effect does to every pixel before and after its blur runs inside
// the first and the last step (`Pixels` in blur.rs), not in passes of its own: a
// full-resolution pass is bound by memory bandwidth, whatever it computes.
// `first` takes the premultiplied source texel, `last` the blurred one at `p`
// and may read the unblurred source there (`original_at`). The code that comes
// after this file defines both, `source`: the premultiplied source texel, and
// `enlarged` (see `enlarge`).

@group(0) @binding(0) var<uniform> u: Params;
@group(0) @binding(1) var src: texture_2d<f32>;
@group(0) @binding(2) var dst: texture_storage_2d<WORKING_FORMAT, write>;

struct Params {
    src_rect: vec4<i32>,
    dst_rect: vec4<i32>,
    src_origin: vec2<i32>,
    dst_origin: vec2<i32>,
    // Pyramid grid: level texel t covers [base + t * factor, base + (t + 1) * factor).
    base: vec2<i32>,
    factor: vec2<i32>,
    axis: u32,
    clamp_mode: u32,
    radius: i32,
    // box_rounds: boxes over each other.
    rounds: u32,
    // Box blur: fractional weight of the outermost taps, run length per thread
    // (box_rounds: outputs per tile).
    frac: f32,
    seg: i32,
    load_gamma: f32,
    store_gamma: f32,
    // conv_line: normalised weights by offset, symmetric and zero padded:
    // weights[WPAD + d] for d in -WPAD..=WPAD (0 where |d| > radius).
    // `weights` is read as a flat f32 table of 108 entries.
    weights: array<vec4<f32>, 27>,
    // Colour of `src` and of `original`: 0 = premultiplied, 1 = straight,
    // 2 = opaque (alpha is 1 whatever the texture holds).
    source_alpha: u32,
    original_alpha: u32,
    original_origin: vec2<i32>,
    original_rect: vec4<i32>,
    // box_level: the centres of the source's first and last pixel along the
    // axis, in texels, and the round from which on they are what is repeated.
    ends: vec2<f32>,
    ends_from: u32,
    // Alpha lost for every pixel between one and its giver (`Givers` in blur.rs).
    giver_step: f32,
    args: array<vec4<f32>, 5>,
    // How the step writes (`fx_stored`).
    store: u32,
}

fn premultiplied(c: vec4<f32>, alpha: u32) -> vec4<f32> {
    if (alpha == 1u) {
        return vec4<f32>(c.rgb * c.a, c.a);
    }
    if (alpha == 2u) {
        return vec4<f32>(c.rgb, 1.0);
    }
    return c;
}

// Premultiplied colour with its straight colour raised to `g` (sign kept).
fn regamma(c: vec4<f32>, g: f32) -> vec4<f32> {
    if (g == 1.0 || c.a <= 0.0) {
        return c;
    }
    let s = c.rgb / c.a;
    return vec4<f32>(sign(s) * pow(abs(s), vec3<f32>(g)) * c.a, c.a);
}

// Source texel `q` (texture coordinates), in the working light.
fn texel(q: vec2<i32>) -> vec4<f32> {
    return regamma(first(source(q)), u.load_gamma);
}

fn load_src(p: vec2<i32>) -> vec4<f32> {
    var q = p;
    if (u.clamp_mode == 1u) {
        q = clamp(p, u.src_rect.xy, u.src_rect.zw - vec2<i32>(1));
    } else if (any(p < u.src_rect.xy) || any(p >= u.src_rect.zw)) {
        return vec4<f32>(0.0);
    }
    return texel(q - u.src_origin);
}

// Along-axis coordinate of `p` and the source's extent on that axis.
fn along(p: vec2<i32>) -> vec3<i32> {
    if (u.axis == 0u) {
        return vec3<i32>(p.x, u.src_rect.x, u.src_rect.z);
    }
    return vec3<i32>(p.y, u.src_rect.y, u.src_rect.w);
}

// `clamp_mode` 2: the weight of the conv_line taps of output `p` that fall
// inside the source (1 away from its edges).
fn inside_weight(p: vec2<i32>, r: i32) -> f32 {
    let a = along(p);
    if (a.x - r >= a.y && a.x + r < a.z) {
        return 1.0;
    }
    // Outputs past the source's end (never stored) keep a non-zero weight.
    var w = 1e-6;
    for (var d = -r; d <= r; d = d + 1) {
        if (a.x + d >= a.y && a.x + d < a.z) {
            w = w + line_weights[WPAD + d];
        }
    }
    return w;
}

fn store_dst(p: vec2<i32>, c: vec4<f32>) {
    // The Gaussian's negative lobe goes below black, and next to hard edges
    // above white and full alpha: what 8 and 16 bpc cut off, AE keeps in 32.
    let v = last(p, regamma(c, u.store_gamma));
    textureStore(dst, p - u.dst_origin, fx_stored(v, u.store));
}

fn axis_step() -> vec2<i32> {
    return select(vec2<i32>(0, 1), vec2<i32>(1, 0), u.axis == 0u);
}

// ---- Separable convolution along one axis (Gaussian, or box up to MAX_TAPS) --
//
// A workgroup computes a tile of TA outputs along the axis × LINES lines across
// it; the TA + 2R source texels of each line are loaded once into workgroup
// memory (`Cached`: at the precision of the working format, blur.rs). Each
// invocation computes OUT consecutive outputs, so every cached texel read feeds
// OUT accumulators: the tap loop is bound by workgroup-memory reads. Weights
// (normalised) come from the uniform and are laid out symmetrically, zero
// padded, so the loop has no branches.

const OUT: i32 = 8;
const TA: i32 = 128; // ALONG invocations × OUT
const ALONG: i32 = 16;
const MAX_TAPS: i32 = 44;
const LINE: i32 = 216; // TA + 2 * MAX_TAPS
const WPAD: i32 = 52;  // MAX_TAPS + OUT: offset of tap 0 in line_weights

var<workgroup> line_cache: array<Cached, LINES * LINE>;
var<workgroup> line_weights: array<f32, 108>;   // 2 * WPAD + 1, rounded up
// EVEN: whether all of a tile's texels are alike, from their least and most.
var<workgroup> line_least: atomic<u32>;
var<workgroup> line_most: atomic<u32>;

fn emit(p: vec2<i32>, c: vec4<f32>, r: i32) {
    if (any(p >= u.dst_rect.zw)) {
        return;
    }
    var weight = 1.0;
    if (u.clamp_mode == 2u) {
        weight = inside_weight(p, r);
    }
    store_dst(p, c / weight);
}

@compute @workgroup_size(ALONG, LINES, 1)
fn conv_line(
    @builtin(workgroup_id) wg: vec3<u32>,
    @builtin(local_invocation_id) lid: vec3<u32>,
) {
    let r = clamp(u.radius, 0, MAX_TAPS);
    let la = i32(lid.x);
    let lc = i32(lid.y);
    let along0 = i32(wg.x) * TA;
    let across = i32(wg.y) * LINES + lc;
    var origin: vec2<i32>;
    var step: vec2<i32>;
    if (u.axis == 0u) {
        origin = u.dst_rect.xy + vec2<i32>(along0, across);
        step = vec2<i32>(1, 0);
    } else {
        origin = u.dst_rect.xy + vec2<i32>(across, along0);
        step = vec2<i32>(0, 1);
    }
    let row = lc * LINE;
    if (EVEN) {
        if (la + lc == 0) {
            atomicStore(&line_least, 0xffffffffu);
            atomicStore(&line_most, 0u);
        }
        workgroupBarrier();
    }
    var least = 0xffffffffu;
    var most = 0u;
    for (var k = la; k < TA + 2 * r; k = k + ALONG) {
        let c = cached(load_src(origin + step * (k - r)));
        line_cache[row + k] = c;
        if (EVEN) {
            least = min(least, even_bits(c));
            most = max(most, even_bits(c));
        }
    }
    if (EVEN) {
        atomicMin(&line_least, least);
        atomicMax(&line_most, most);
    }
    // The symmetric weight table into workgroup memory (read as a broadcast in
    // the tap loop; reading it from the uniform with a computed index is slower).
    for (var i = lc * ALONG + la; i < 108; i = i + LINES * ALONG) {
        line_weights[i] = u.weights[i / 4][i % 4];
    }
    workgroupBarrier();
    let a0 = la * OUT;
    let p = origin + step * a0;
    // Where all texels are alike all outputs are: summed up once, as below (the
    // weights' sum is not quite 1).
    if (EVEN && atomicLoad(&line_least) == atomicLoad(&line_most)) {
        let v = uncached(line_cache[row]);
        var alike = vec4<f32>(0.0);
        for (var t = 0; t <= 2 * r; t = t + 1) {
            alike = alike + v * line_weights[WPAD + t - r];
        }
        for (var j = 0; j < OUT; j = j + 1) {
            emit(p + step * j, alike, r);
        }
        return;
    }
    // Outputs a0 .. a0 + OUT - 1; output j reads cache entries base + j .. base + j + 2r.
    let base = row + a0;
    var acc0 = vec4<f32>(0.0);
    var acc1 = vec4<f32>(0.0);
    var acc2 = vec4<f32>(0.0);
    var acc3 = vec4<f32>(0.0);
    var acc4 = vec4<f32>(0.0);
    var acc5 = vec4<f32>(0.0);
    var acc6 = vec4<f32>(0.0);
    var acc7 = vec4<f32>(0.0);
    var w1 = 0.0;
    var w2 = 0.0;
    var w3 = 0.0;
    var w4 = 0.0;
    var w5 = 0.0;
    var w6 = 0.0;
    var w7 = 0.0;
    for (var t = 0; t < 2 * r + OUT; t = t + 1) {
        let v = uncached(line_cache[base + t]);
        // Output j weighs entry t by its offset t - j - r: output 0's weight
        // now is output 1's next (one read each round, not eight).
        let w0 = line_weights[WPAD + t - r];
        acc0 = acc0 + v * w0;
        acc1 = acc1 + v * w1;
        acc2 = acc2 + v * w2;
        acc3 = acc3 + v * w3;
        acc4 = acc4 + v * w4;
        acc5 = acc5 + v * w5;
        acc6 = acc6 + v * w6;
        acc7 = acc7 + v * w7;
        w7 = w6;
        w6 = w5;
        w5 = w4;
        w4 = w3;
        w3 = w2;
        w2 = w1;
        w1 = w0;
    }
    // One copy of what an effect does to the result (`last`): eight of Glow's
    // took Windows' FXC seconds and crashed its software adapter (WARP).
    var made = array<vec4<f32>, OUT>(acc0, acc1, acc2, acc3, acc4, acc5, acc6, acc7);
    for (var j = 0; j < OUT; j = j + 1) {
        emit(p + step * j, made[j], r);
    }
}

// ---- Block-average downsample -------------------------------------------------
//
// Destination texel t (level coordinates) = mean of the source block
// [base + t * factor, base + (t + 1) * factor).

@compute @workgroup_size(8, 8, 1)
fn downsample(@builtin(global_invocation_id) id: vec3<u32>) {
    let t = u.dst_rect.xy + vec2<i32>(id.xy);
    if (any(t >= u.dst_rect.zw)) {
        return;
    }
    let p0 = u.base + t * u.factor;
    var acc = vec4<f32>(0.0);
    if (all(p0 >= u.src_rect.xy) && all(p0 + u.factor <= u.src_rect.zw)) {
        // Block inside the source: plain loads, no addressing per texel.
        let q0 = p0 - u.src_origin;
        if (u.factor.x % 4 == 0) {
            // Four independent loads per step so they are issued together.
            for (var y = 0; y < u.factor.y; y = y + 1) {
                for (var x = 0; x < u.factor.x; x = x + 4) {
                    let q = q0 + vec2<i32>(x, y);
                    let a = texel(q);
                    let b = texel(q + vec2<i32>(1, 0));
                    let c = texel(q + vec2<i32>(2, 0));
                    let d = texel(q + vec2<i32>(3, 0));
                    acc = acc + ((a + b) + (c + d));
                }
            }
        } else {
            for (var y = 0; y < u.factor.y; y = y + 1) {
                for (var x = 0; x < u.factor.x; x = x + 1) {
                    acc = acc + texel(q0 + vec2<i32>(x, y));
                }
            }
        }
    } else {
        for (var y = 0; y < u.factor.y; y = y + 1) {
            for (var x = 0; x < u.factor.x; x = x + 1) {
                acc = acc + load_src(p0 + vec2<i32>(x, y));
            }
        }
    }
    store_dst(t, acc / f32(u.factor.x * u.factor.y));
}

// ---- Bilinear upsample from a pyramid level -----------------------------------
//
// Output pixel p (centre p + 0.5) reads the level at texel coordinate
// (p + 0.5 - base) / factor - 0.5 (level texel t has its centre at
// base + (t + 0.5) * factor).

@compute @workgroup_size(8, 8, 1)
fn upsample(@builtin(global_invocation_id) id: vec3<u32>) {
    let p = u.dst_rect.xy + vec2<i32>(id.xy);
    if (any(p >= u.dst_rect.zw)) {
        return;
    }
    let f = vec2<f32>(u.factor);
    let q = (vec2<f32>(p - u.base) + vec2<f32>(0.5)) / f - vec2<f32>(0.5);
    let i = vec2<i32>(floor(q));
    let w = q - floor(q);
    var a: vec4<f32>;
    var b: vec4<f32>;
    var c: vec4<f32>;
    var d: vec4<f32>;
    if (all(i >= u.src_rect.xy) && all(i + vec2<i32>(1) < u.src_rect.zw)) {
        let j = i - u.src_origin;
        a = textureLoad(src, j, 0);
        b = textureLoad(src, j + vec2<i32>(1, 0), 0);
        c = textureLoad(src, j + vec2<i32>(0, 1), 0);
        d = textureLoad(src, j + vec2<i32>(1, 1), 0);
    } else {
        a = load_src(i);
        b = load_src(i + vec2<i32>(1, 0));
        c = load_src(i + vec2<i32>(0, 1));
        d = load_src(i + vec2<i32>(1, 1));
    }
    store_dst(p, mix(mix(a, b, w.x), mix(c, d, w.x), w.y));
}

// ---- Halving (blur/fit.rs) ------------------------------------------------------
//
// Destination texel t = the source's block of two pixels a side and one more around
// it, weighed by [1 3 3 1] / 8 along each axis. Along an axis with a factor of 1 it is
// the source's texel.

const HALVED: vec4<f32> = vec4<f32>(0.125, 0.375, 0.375, 0.125);
const WHOLE: vec4<f32> = vec4<f32>(0.0, 1.0, 0.0, 0.0);

@compute @workgroup_size(8, 8, 1)
fn halve(@builtin(global_invocation_id) id: vec3<u32>) {
    let t = u.dst_rect.xy + vec2<i32>(id.xy);
    if (all(t < u.dst_rect.zw)) {
        store_dst(t, halved(t));
    }
}

fn halved(t: vec2<i32>) -> vec4<f32> {
    let corner = u.base + t * u.factor - vec2<i32>(1);
    var across = select(WHOLE, HALVED, u.factor.x > 1);
    var down = select(WHOLE, HALVED, u.factor.y > 1);
    let inside = all(corner >= u.src_rect.xy) && all(corner + vec2<i32>(4) <= u.src_rect.zw);
    var acc = vec4<f32>(0.0);
    for (var y = 0; y < 4; y = y + 1) {
        if (down[y] == 0.0) {
            continue;
        }
        let p = corner + vec2<i32>(0, y);
        var line: mat4x4<f32>;
        if (inside) {
            // Four independent loads, issued together.
            let q = p - u.src_origin;
            line = mat4x4<f32>(
                texel(q),
                texel(q + vec2<i32>(1, 0)),
                texel(q + vec2<i32>(2, 0)),
                texel(q + vec2<i32>(3, 0)),
            );
        } else {
            line = mat4x4<f32>(
                load_src(p),
                load_src(p + vec2<i32>(1, 0)),
                load_src(p + vec2<i32>(2, 0)),
                load_src(p + vec2<i32>(3, 0)),
            );
        }
        acc = acc + line * across * down[y];
    }
    return acc;
}

// `halve` with eight texels a side (`Filter::Eight` in fit.rs), of an image that costs
// something to read: a group reads each texel once, adds them up along its rows, and
// those along its columns.

const EIGHT: vec4<f32> = vec4<f32>(1.0, 7.0, 21.0, 35.0) / 128.0;
const WIDE: i32 = 22; // texels a side that eight halved ones are made of
var<workgroup> wide_texels: array<Cached, 484>; // WIDE * WIDE
var<workgroup> wide_rows: array<vec4<f32>, 176>; // 8 * WIDE

@compute @workgroup_size(8, 8, 1)
fn halve_wide(
    @builtin(workgroup_id) wg: vec3<u32>,
    @builtin(local_invocation_id) lid: vec3<u32>,
    @builtin(local_invocation_index) index: u32,
) {
    let two = u.factor > vec2<i32>(1);
    let size = select(vec2<i32>(8), vec2<i32>(WIDE), two);
    let t0 = u.dst_rect.xy + vec2<i32>(wg.xy) * 8;
    let corner = u.base + t0 * u.factor - select(vec2<i32>(0), vec2<i32>(3), two);
    for (var k = i32(index); k < size.x * size.y; k = k + 64) {
        wide_texels[k] = cached(load_src(corner + vec2<i32>(k % size.x, k / size.x)));
    }
    workgroupBarrier();
    for (var k = i32(index); k < 8 * size.y; k = k + 64) {
        let at = k / 8 * size.x + k % 8 * u.factor.x;
        var sum = uncached(wide_texels[at]);
        if (two.x) {
            sum = (sum + uncached(wide_texels[at + 7])) * EIGHT.x
                + (uncached(wide_texels[at + 1]) + uncached(wide_texels[at + 6])) * EIGHT.y
                + (uncached(wide_texels[at + 2]) + uncached(wide_texels[at + 5])) * EIGHT.z
                + (uncached(wide_texels[at + 3]) + uncached(wide_texels[at + 4])) * EIGHT.w;
        }
        wide_rows[k] = sum;
    }
    workgroupBarrier();
    let t = t0 + vec2<i32>(lid.xy);
    if (any(t >= u.dst_rect.zw)) {
        return;
    }
    let at = i32(lid.y) * u.factor.y * 8 + i32(lid.x);
    var sum = wide_rows[at];
    if (two.y) {
        sum = (sum + wide_rows[at + 56]) * EIGHT.x
            + (wide_rows[at + 8] + wide_rows[at + 48]) * EIGHT.y
            + (wide_rows[at + 16] + wide_rows[at + 40]) * EIGHT.z
            + (wide_rows[at + 24] + wide_rows[at + 32]) * EIGHT.w;
    }
    store_dst(t, sum);
}

// ---- Enlarging a level with the cubic B-spline ----------------------------------
//
// Output pixel p lies at the same texel coordinate as in `upsample`, and gets the
// 4 x 4 texels around it (`enlarged`, which comes after this file). Along an axis
// that was not halved it lies on a texel, and gets that.

@compute @workgroup_size(8, 8, 1)
fn enlarge(@builtin(global_invocation_id) id: vec3<u32>) {
    let p = u.dst_rect.xy + vec2<i32>(id.xy);
    if (any(p >= u.dst_rect.zw)) {
        return;
    }
    let at = (vec2<f32>(p - u.base) + vec2<f32>(0.5)) / vec2<f32>(u.factor) - vec2<f32>(0.5);
    let i = floor(at);
    store_dst(p, enlarged(vec2<i32>(i) - u.src_origin, at - i));
}

// The B-spline's weights along an axis of the texels before and at i (in x: the
// second's share of the two, in y: what both have), and of the two after it.
//
// The shares are of 256, as finely as GPUs filter between two texels. What the two
// pairs have makes up for the rest: a slope stays a straight one. Shares a GPU rounds
// by itself make a pixel's place among its texels show, and a thin line flicker by a
// level of 255 as it moves.
struct Spline {
    near: vec2<f32>,
    far: vec2<f32>,
}

fn spline(t: f32, halved: bool) -> Spline {
    if (!halved) {
        // (Both on texel i.)
        return Spline(vec2<f32>(1.0, 1.0), vec2<f32>(-1.0, 0.0));
    }
    let s = 1.0 - t;
    let before = s * s * s / 6.0;
    let at = (4.0 - 3.0 * t * t * (2.0 - t)) / 6.0;
    let last = t * t * t / 6.0;
    let two = before + at;
    let share = round(vec2<f32>(at / two, last / (1.0 - two)) * 256.0) / 256.0;
    let near = (1.0 + share.y - t) / (2.0 + share.y - share.x);
    return Spline(vec2<f32>(share.x, near), vec2<f32>(share.y, 1.0 - near));
}

// ---- Nothing to blur, only `first` and `last` ----------------------------------

@compute @workgroup_size(8, 8, 1)
fn still(@builtin(global_invocation_id) id: vec3<u32>) {
    let p = u.dst_rect.xy + vec2<i32>(id.xy);
    if (all(p < u.dst_rect.zw)) {
        store_dst(p, load_src(p));
    }
}

// ---- Boxes over each other along one axis --------------------------------------
//
// `rounds` boxes of width 2 * radius - 1 plus the two outermost taps at weight
// `frac` (1 for a whole radius), in one pass: a workgroup reads the source of
// `seg` outputs of a few lines once and runs the rounds in workgroup memory,
// each invocation a running sum over its part of the line (two reads per
// output, whatever the radius). With Repeat Edge Pixels every round repeats
// the edge of what the one before made.
//
// `box_level` does so at a pyramid level, whose texels do not end where the
// source does: what is repeated is the value where its outermost pixels have
// their centres (`ends`), between two texels: a round goes on smoothly in the
// texel beyond.

const SPAN: i32 = 512; // seg + 2 * radius * rounds, at most
const RUNS: i32 = 64;  // invocations along a line

var<workgroup> round_cache: array<Cached, 2 * BOX_LINES * SPAN>;

@compute @workgroup_size(RUNS, BOX_LINES, 1)
fn box_rounds(
    @builtin(workgroup_id) wg: vec3<u32>,
    @builtin(local_invocation_id) lid: vec3<u32>,
) {
    rounds_of(wg, lid, false);
}

@compute @workgroup_size(RUNS, BOX_LINES, 1)
fn box_level(
    @builtin(workgroup_id) wg: vec3<u32>,
    @builtin(local_invocation_id) lid: vec3<u32>,
) {
    rounds_of(wg, lid, true);
}

// What a round reads: the entries lo to hi of a line that starts at `at`, and
// beyond them `before` and `after`, or (not `ends`) the outermost entries.
struct Line {
    at: i32,
    lo: i32,
    hi: i32,
    ends: bool,
    before: vec4<f32>,
    after: vec4<f32>,
}

fn entry(l: Line, k: i32) -> vec4<f32> {
    if (l.ends && k < l.lo) {
        return l.before;
    }
    if (l.ends && k > l.hi) {
        return l.after;
    }
    return uncached(round_cache[l.at + clamp(k, l.lo, l.hi)]);
}

// `level`: a constant, `box_level`.
fn rounds_of(wg: vec3<u32>, lid: vec3<u32>, level: bool) {
    let r = u.radius;
    let reach = r * i32(u.rounds);
    let n = min(u.seg + 2 * reach, SPAN);
    let la = i32(lid.x);
    let across = i32(wg.y) * BOX_LINES + i32(lid.y);
    // The line's entry 0, and the source's ends in entries.
    let start = select(u.dst_rect.y, u.dst_rect.x, u.axis == 0u) + i32(wg.x) * u.seg - reach;
    var lo = 0;
    var hi = n - 1;
    if (u.clamp_mode == 1u) {
        lo = clamp(select(u.src_rect.y, u.src_rect.x, u.axis == 0u) - start, 0, n - 1);
        hi = clamp(select(u.src_rect.w, u.src_rect.z, u.axis == 0u) - 1 - start, 0, n - 1);
    }
    let step = axis_step();
    let origin = select(
        vec2<i32>(u.dst_rect.x + across, start),
        vec2<i32>(start, u.dst_rect.y + across),
        u.axis == 0u,
    );
    // The two halves of the cache: what a round reads and what it makes.
    var line = Line(i32(lid.y) * SPAN, lo, hi, false, vec4<f32>(0.0), vec4<f32>(0.0));
    var makes = line.at + BOX_LINES * SPAN;
    for (var k = la; k < n; k = k + RUNS) {
        round_cache[line.at + k] = cached(load_src(origin + step * k));
    }
    let norm = 1.0 / (f32(2 * r - 1) + 2.0 * u.frac);
    for (var round = 1; round <= i32(u.rounds); round = round + 1) {
        workgroupBarrier();
        // The entries this round has all the taps of, a run for each invocation.
        let first = r * round;
        if (level && u.clamp_mode == 1u && round >= i32(u.ends_from)) {
            let ends = u.ends - vec2<f32>(f32(start));
            // An end that is not in the line: no entry beyond it is read.
            let at = clamp(vec2<i32>(floor(ends)), vec2<i32>(-1), vec2<i32>(n - 1));
            let a = line.at + clamp(at, vec2<i32>(0), vec2<i32>(n - 2));
            let w = saturate(ends - vec2<f32>(at));
            line.before = mix(uncached(round_cache[a.x]), uncached(round_cache[a.x + 1]), w.x);
            line.after = mix(uncached(round_cache[a.y]), uncached(round_cache[a.y + 1]), w.y);
            line.lo = at.x + 1;
            line.hi = at.y;
            line.ends = true;
        }
        let run = (n - 2 * first + RUNS - 1) / RUNS;
        let begin = first + la * run;
        let end = min(begin + run, n - first);
        var sum = vec4<f32>(0.0);
        if (begin < end) {
            for (var k = begin - r + 1; k < begin + r; k = k + 1) {
                sum = sum + entry(line, k);
            }
        }
        var before = entry(line, begin - r);
        for (var k = begin; k < end; k = k + 1) {
            let next = entry(line, k + r);
            let made = (sum + (before + next) * u.frac) * norm;
            if (round == i32(u.rounds)) {
                let p = origin + step * k;
                if (all(p < u.dst_rect.zw)) {
                    store_dst(p, made);
                }
            } else {
                round_cache[makes + k] = cached(made);
            }
            before = entry(line, k - r + 1);
            sum = sum + next - before;
        }
        let made_at = makes;
        makes = line.at;
        line.at = made_at;
    }
}

// ---- Box filter along one axis (sliding window) --------------------------------
//
// Width 2 * radius + 1 plus the two outermost taps at weight `frac` (fractional
// radius). Invocation x = the row (axis 0) or column (axis 1); invocation y =
// a run of `seg` consecutive outputs along the axis, computed with a running
// sum (O(1) per output).

@compute @workgroup_size(64, 1, 1)
fn box_line(@builtin(global_invocation_id) id: vec3<u32>) {
    let step = axis_step();
    let across = select(u.dst_rect.x, u.dst_rect.y, u.axis == 0u) + i32(id.x);
    let across_end = select(u.dst_rect.z, u.dst_rect.w, u.axis == 0u);
    if (across >= across_end) {
        return;
    }
    let along0 = select(u.dst_rect.y, u.dst_rect.x, u.axis == 0u) + i32(id.y) * u.seg;
    let along_end = min(select(u.dst_rect.w, u.dst_rect.z, u.axis == 0u), along0 + u.seg);
    if (along0 >= along_end) {
        return;
    }
    var start: vec2<i32>;
    if (u.axis == 0u) {
        start = vec2<i32>(along0, across);
    } else {
        start = vec2<i32>(across, along0);
    }
    let r = u.radius;
    let norm = 1.0 / (f32(2 * r + 1) + 2.0 * u.frac);
    var sum = vec4<f32>(0.0);
    for (var k = -r; k <= r; k = k + 1) {
        sum = sum + load_src(start + step * k);
    }
    var p = start;
    for (var a = along0; a < along_end; a = a + 1) {
        var v = sum;
        if (u.frac > 0.0) {
            v = v + (load_src(p - step * (r + 1)) + load_src(p + step * (r + 1))) * u.frac;
        }
        if (u.clamp_mode == 2u) {
            // Only the window's samples inside the source count.
            let e = along(p);
            let n = f32(max(0, min(e.x + r, e.z - 1) - max(e.x - r, e.y) + 1));
            let ends = f32(e.x - r - 1 >= e.y) + f32(e.x + r + 1 < e.z);
            store_dst(p, v / max(n + ends * u.frac, 1e-6));
        } else {
            store_dst(p, v * norm);
        }
        sum = sum + load_src(p + step * (r + 1)) - load_src(p - step * r);
        p = p + step;
    }
}
