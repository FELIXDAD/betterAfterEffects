// Refine Soft Matte, Refine Hard Matte and Key Cleaner, all but the equations of
// matting.wgsl. Images cover the layer (`area`); `alpha_of` is the matte as it comes in.

struct Refine {
    input: FxImage,
    // Another frame of the layer.
    other: FxImage,
    area: vec4i,
    // Of what is written, and how many pixels of the layer one of its is wide.
    size: vec2i,
    cell: i32,
    reach: i32,
    a: vec4f,
    b: vec4f,
    c: vec4f,
    how: vec4u,
    // The motion to another frame: where it is, its size, pixels to a texel.
    region: vec4i,
    motion: vec4f,
}

@group(0) @binding(0) var<uniform> u: Refine;
@group(0) @binding(1) var picture: texture_2d<f32>;
@group(0) @binding(2) var tex1: texture_2d<f32>;
@group(0) @binding(3) var tex2: texture_2d<f32>;
@group(0) @binding(4) var tex3: texture_2d<f32>;
@group(0) @binding(5) var tex4: texture_2d<f32>;
@group(0) @binding(8) var out: texture_storage_2d<OUT_FORMAT, write>;
@group(0) @binding(9) var out1: texture_storage_2d<rgba32float, write>;
@group(0) @binding(10) var out2: texture_storage_2d<rgba32float, write>;
@group(0) @binding(11) var out3: texture_storage_2d<rgba32float, write>;
@group(0) @binding(12) var<storage, read> slots: array<u32>;
@group(0) @binding(13) var<storage, read> vectors: array<f32>;

const TILE: i32 = 8;

fn beyond(id: vec3u) -> bool { return any(vec2i(id.xy) >= u.size); }
fn layer() -> vec2i { return u.area.zw - u.area.xy; }
fn source(p: vec2i) -> vec4f { return fx_load(picture, u.input, p, true); }
// Colours under nothing come with a trace of alpha (kept_colors.wgsl).
fn plain(a: f32) -> f32 { return select(saturate(a), 0.0, a < 1.0 / 4096.0); }
// Nearly nothing and nearly all count as nothing and all, from `u.b.x` off either.
fn clean(a: f32) -> f32 {
    return select(select(a, 0.0, a <= u.b.x), 1.0, a >= 1.0 - u.b.x);
}
fn alpha_of(p: vec2i) -> f32 {
    if u.how.x == 1u { return textureLoad(tex1, clamp(p, vec2i(0), layer() - 1), 0).x; }
    return plain(source(clamp(p, vec2i(0), layer() - 1)).a);
}

// ---- Where there is something to do ----

// The least and the greatest alpha of a tile.
@compute @workgroup_size(8, 8)
fn tiles(@builtin(global_invocation_id) id: vec3u) {
    if beyond(id) { return; }
    let first = vec2i(id.xy) * TILE;
    let last = min(first + TILE, layer());
    var low = 1.0;
    var high = 0.0;
    for (var y = first.y; y < last.y; y++) {
        for (var x = first.x; x < last.x; x++) {
            let a = clean(alpha_of(vec2i(x, y)));
            low = min(low, a);
            high = max(high, a);
        }
    }
    textureStore(out, id.xy, vec4f(low, high, 0.0, 0.0));
}

// The same of all tiles up to `reach` away, along one axis (`how.y`).
@compute @workgroup_size(8, 8)
fn near(@builtin(global_invocation_id) id: vec3u) {
    if beyond(id) { return; }
    let along = select(vec2i(1, 0), vec2i(0, 1), u.how.y == 1u);
    var low = 1.0;
    var high = 0.0;
    for (var i = -u.reach; i <= u.reach; i++) {
        let c = textureLoad(tex1, clamp(vec2i(id.xy) + along * i, vec2i(0), u.size - 1), 0);
        low = min(low, c.x);
        high = max(high, c.y);
    }
    textureStore(out, id.xy, vec4f(low, high, 0.0, 0.0));
}

// Whether the matte is one value around pixel `p` of the layer (`tex4`: near).
fn even(p: vec2i) -> bool {
    let c = textureLoad(tex4, clamp(p, vec2i(0), layer() - 1) / TILE, 0);
    return c.x == c.y;
}

// ---- The region in which edge details are looked for ----

// 0: outside, 1: inside, else in between.
fn side(p: vec2i) -> f32 {
    let q = clamp(p, vec2i(0), u.size - 1);
    if u.cell > 1 { return textureLoad(tex2, q, 0).a; }
    let a = alpha_of(q);
    return select(select(0.5, 0.0, a < 0.001), 1.0, a > 0.999);
}

// How far it is along the row to what is not inside, and to what is not outside.
@compute @workgroup_size(8, 8)
fn rows(@builtin(global_invocation_id) id: vec3u) {
    if beyond(id) { return; }
    let p = vec2i(id.xy);
    let far = f32(u.reach + 2);
    var d = vec2f(far);
    // (Where one value is all around nobody looks.)
    if even(p * u.cell) { return; }
    for (var i = 0; i <= u.reach; i++) {
        let l = side(p - vec2i(i, 0));
        let r = side(p + vec2i(i, 0));
        let t = f32(i);
        d = min(d, vec2f(select(far, t, l != 1.0 || r != 1.0), select(far, t, l != 0.0 || r != 0.0)));
        if all(d < vec2f(far)) { break; }
    }
    textureStore(out, id.xy, vec4f(d, 0.0, 0.0));
}

fn along(p: vec2i) -> vec2f {
    let q = clamp(p, vec2i(0), u.size - 1);
    if even(q * u.cell) {
        let c = textureLoad(tex4, min(q * u.cell, layer() - 1) / TILE, 0).x;
        return select(vec2f(0.0), vec2f(f32(u.reach + 2)), vec2<bool>(c == 1.0, c == 0.0));
    }
    return textureLoad(tex1, q, 0).xy;
}

// x: 1 inside, 0 outside; y: 1 where it is to be found; z: a first guess. Nothing is
// written where one value is all around.
@compute @workgroup_size(8, 8)
fn columns(@builtin(global_invocation_id) id: vec3u) {
    if beyond(id) { return; }
    let p = vec2i(id.xy);
    if even(p * u.cell) { return; }
    var d = along(p);
    d = d * d;
    for (var i = 1; i <= u.reach; i++) {
        let a = along(p - vec2i(0, i));
        let b = along(p + vec2i(0, i));
        d = min(d, min(a * a, b * b) + f32(i * i));
    }
    d = sqrt(d);
    let reach = u.a.x;
    let inside = d.x > reach;
    let outside = d.y > reach;
    let e = (min(d.x, reach) - min(d.y, reach)) / max(reach, 1.0);
    textureStore(out, id.xy, vec4f(
        select(0.0, 1.0, inside), select(1.0, 0.0, inside || outside), 0.5 + 0.5 * e, 0.0));
}

// Half as large: the colours, and in alpha the side if all four are on one.
@compute @workgroup_size(8, 8)
fn halve(@builtin(global_invocation_id) id: vec3u) {
    if beyond(id) || even(vec2i(id.xy) * u.cell) { return; }
    let n = u.how.y;
    let top = u.region.xy - 1;
    var sum = vec3f(0.0);
    var sides = 0.0;
    for (var i = 0; i < 4; i++) {
        let q = min(vec2i(id.xy) * 2 + vec2i(i & 1, i >> 1u), top);
        if n == 0u {
            sum += source(q).rgb;
            let a = alpha_of(q);
            sides += select(select(0.5, 0.0, a < 0.001), 1.0, a > 0.999);
        } else {
            let c = textureLoad(tex2, q, 0);
            sum += c.rgb;
            sides += c.a;
        }
    }
    textureStore(out, id.xy, vec4f(sum * 0.25, select(select(0.5, 0.0, sides == 0.0), 1.0, sides == 4.0)));
}

// The region half as large: to be found only where all four are.
@compute @workgroup_size(8, 8)
fn halve_region(@builtin(global_invocation_id) id: vec3u) {
    if beyond(id) || even(vec2i(id.xy) * u.cell) { return; }
    let top = u.region.xy - 1;
    var found = 0.0;
    var guess = 0.0;
    var open = 0.0;
    for (var i = 0; i < 4; i++) {
        let s = textureLoad(tex1, min(vec2i(id.xy) * 2 + vec2i(i & 1, i >> 1u), top), 0);
        open += s.y;
        guess += s.z;
        found += select(s.x, s.z, s.y == 1.0);
    }
    textureStore(out, id.xy, vec4f(
        select(0.0, 1.0, found > 2.0), select(0.0, 1.0, open == 4.0), guess * 0.25, 0.0));
}

// ---- Key Cleaner: the line through the colours of a window ----

// What a window sums up, averaged over a cell. Colours count from 0.5, which keeps
// their squares exact.
@compute @workgroup_size(8, 8)
fn moments(@builtin(global_invocation_id) id: vec3u) {
    if beyond(id) { return; }
    let first = vec2i(id.xy) * u.cell;
    var m = array<vec4f, 4>();
    if !even(first + u.cell / 2) {
        let last = min(first + u.cell, layer());
        for (var y = first.y; y < last.y; y++) {
            for (var x = first.x; x < last.x; x++) {
                let c = source(vec2i(x, y));
                let i = c.rgb - 0.5;
                let a = clean(alpha_of(vec2i(x, y)));
                m[0] += vec4f(i, a);
                m[1] += vec4f(i * i, i.r * i.g);
                m[2] += vec4f(i.r * i.b, i.g * i.b, 1.0, 0.0);
                m[3] += vec4f(i * a, 0.0);
            }
        }
    }
    textureStore(out, id.xy, m[0]);
    textureStore(out1, id.xy, m[1]);
    textureStore(out2, id.xy, m[2]);
    textureStore(out3, id.xy, m[3]);
}

fn cell_even(p: vec2i) -> bool { return even(p * u.cell + u.cell / 2); }

@compute @workgroup_size(8, 8)
fn sums(@builtin(global_invocation_id) id: vec3u) {
    if beyond(id) { return; }
    let p = vec2i(id.xy);
    var m = array<vec4f, 4>();
    if !cell_even(p) {
        for (var x = max(p.x - u.reach, 0); x <= min(p.x + u.reach, u.size.x - 1); x++) {
            let q = vec2i(x, p.y);
            m[0] += textureLoad(picture, q, 0);
            m[1] += textureLoad(tex1, q, 0);
            m[2] += textureLoad(tex2, q, 0);
            m[3] += textureLoad(tex3, q, 0);
        }
    }
    textureStore(out, id.xy, m[0]);
    textureStore(out1, id.xy, m[1]);
    textureStore(out2, id.xy, m[2]);
    textureStore(out3, id.xy, m[3]);
}

// The line rgb -> alpha that fits the window around each cell.
@compute @workgroup_size(8, 8)
fn fit(@builtin(global_invocation_id) id: vec3u) {
    if beyond(id) { return; }
    let p = vec2i(id.xy);
    if cell_even(p) {
        textureStore(out, id.xy, vec4f(0.0, 0.0, 0.0, textureLoad(tex4, min(p * u.cell, layer() - 1) / TILE, 0).x));
        return;
    }
    var m = array<vec4f, 4>();
    for (var y = max(p.y - u.reach, 0); y <= min(p.y + u.reach, u.size.y - 1); y++) {
        let q = vec2i(p.x, y);
        m[0] += textureLoad(picture, q, 0);
        m[1] += textureLoad(tex1, q, 0);
        m[2] += textureLoad(tex2, q, 0);
        m[3] += textureLoad(tex3, q, 0);
    }
    let n = 1.0 / max(m[2].z, 1.0);
    let mean = m[0] * n;
    let joint = m[3].xyz * n - mean.xyz * mean.w;
    let square = m[1].xyz * n - mean.xyz * mean.xyz;
    let cross = vec3f(m[1].w, m[2].x, m[2].y) * n - mean.xxy * mean.yzz;
    let line = solve(square + 0.0014, cross, joint);
    // As a line through the colours themselves.
    textureStore(out, id.xy, vec4f(line, mean.w - dot(line, mean.xyz + 0.5)));
}

// x of S x = c, S by its diagonal and rg, rb, gb.
fn solve(d: vec3f, o: vec3f, c: vec3f) -> vec3f {
    let l10 = o.x / d.x;
    let l20 = o.y / d.x;
    let d1 = max(d.y - l10 * o.x, 1e-12);
    let l21 = (o.z - l20 * o.x) / d1;
    let d2 = max(d.z - l20 * o.y - l21 * l21 * d1, 1e-12);
    let y1 = c.y - l10 * c.x;
    let z = (c.z - l20 * c.x - l21 * y1) / d2;
    let y = y1 / d1 - l21 * z;
    return vec3f(c.x / d.x - l10 * y - l20 * z, y, z);
}

// ---- The matte ----

fn line_at(p: vec2i) -> vec4f {
    let size = vec2i(textureDimensions(tex2));
    let used = min(size, (layer() + u.cell - 1) / u.cell);
    let q = (vec2f(p) + 0.5) / f32(u.cell) - 0.5;
    let i = vec2i(floor(q));
    let f = q - vec2f(i);
    let top = used - 1;
    return mix(
        mix(textureLoad(tex2, clamp(i, vec2i(0), top), 0), textureLoad(tex2, clamp(i + vec2i(1, 0), vec2i(0), top), 0), f.x),
        mix(textureLoad(tex2, clamp(i + vec2i(0, 1), vec2i(0), top), 0), textureLoad(tex2, clamp(i + vec2i(1, 1), vec2i(0), top), 0), f.x),
        f.y);
}

// What the equations gave a pixel of the layer; `state`: its region.
fn solved(p: vec2i) -> f32 {
    let across = (layer().x + TILE - 1) / TILE;
    let t = p / TILE;
    let slot = slots[4u + u32(t.y * across + t.x)];
    if slot == 0u { return -1.0; }
    let q = p % TILE;
    return vectors[(slot - 1u) * 512u + u32(q.y * TILE + q.x)];
}

// The matte as it comes in, or with edge details (`how.y`: 1 the equations at full
// size, 2 lines from a smaller one, 3 Key Cleaner's lines). Alpha tells the blur that
// follows what lies in the layer.
fn found(p: vec2i) -> f32 {
    let a = alpha_of(p);
    if (u.how.y == 1u || u.how.y == 2u) && even(p) { return a; }
    switch u.how.y {
        case 1u: {
            let s = textureLoad(tex3, p, 0);
            if s.y == 0.0 { return a; }
            let x = solved(p);
            return saturate(select(x, s.z, x < -0.5));
        }
        case 2u: {
            let s = textureLoad(tex3, p / u.cell, 0);
            if s.y == 0.0 { return a; }
            return saturate(dot(line_at(p), vec4f(source(p).rgb, 1.0)));
        }
        case 3u: {
            if even(p) { return clean(a); }
            return saturate(dot(line_at(p), vec4f(source(p).rgb, 1.0)));
        }
        default: { return a; }
    }
}
@compute @workgroup_size(8, 8)
fn matte(@builtin(global_invocation_id) id: vec3u) {
    if beyond(id) { return; }
    textureStore(out, id.xy, vec4f(vec3f(found(vec2i(id.xy))), 1.0));
}

// ---- Frames before and after ----

fn other_alpha(p: vec2f) -> f32 {
    return plain(fx_bilinear(picture, u.other, p, true).a);
}
fn moved(p: vec2i) -> vec2f {
    if u.motion.z == 0.0 { return vec2f(0.0); }
    let at = (vec2f(p + u.area.xy - u.region.xy) + 0.5) / u.motion.z;
    return flow_at(tex3, at, vec2i(u.motion.xy));
}

// Adds a frame to the matte so far (`tex1`: x the sum, y the weights, z the matte of
// this frame). `how.y` 0: the hard matte's, the other frame's sides moved to where they
// are now; 1: less the more it differs. `how.z`: the first, the last.
@compute @workgroup_size(8, 8)
fn steady(@builtin(global_invocation_id) id: vec3u) {
    if beyond(id) { return; }
    let p = vec2i(id.xy);
    let before = textureLoad(tex1, p, 0);
    let now = before.z;
    let at = vec2f(p + u.area.xy) + 0.5;
    var weight = u.a.x;
    var a: f32;
    if u.how.y == 0u {
        a = step(0.5, other_alpha(at + moved(p) * u.b.y));
    } else {
        a = other_alpha(at);
        let d = a - now;
        weight *= exp(-d * d * u.a.y);
    }
    let sum = before.xy + vec2f(a * weight, weight);
    if (u.how.z & 2u) != 0u {
        textureStore(out, id.xy, vec4f(vec3f(sum.x / sum.y), 1.0));
    } else {
        textureStore(out, id.xy, vec4f(sum, now, 0.0));
    }
}
// What it starts from.
@compute @workgroup_size(8, 8)
fn steady_from(@builtin(global_invocation_id) id: vec3u) {
    if beyond(id) { return; }
    let a = alpha_of(vec2i(id.xy));
    textureStore(out, id.xy, vec4f(a, 1.0, a, 0.0));
}

// ---- Smooth: every outline of the matte rounded ----

// After Effects takes 19 outlines, at every 13 1/3 of 255 and at full.
const LEVELS: i32 = 19;
const STEP: f32 = 19.125;
const APRON: i32 = 18;
const SIDE: i32 = 44;
var<workgroup> level: array<u32, 1936>;
var<workgroup> line_sum: array<f32, 352>;
var<workgroup> lowest: atomic<u32>;
var<workgroup> highest: atomic<u32>;

fn level_of(a: f32) -> u32 {
    if a > 0.999 { return u32(LEVELS); }
    return u32(min(floor(a * STEP + 0.001), f32(LEVELS - 1)));
}
fn bell(i: i32) -> f32 {
    let t = f32(i) * u.a.x;
    return exp(-t * t);
}

@compute @workgroup_size(8, 8)
fn smooth_levels(
    @builtin(workgroup_id) group: vec3u,
    @builtin(local_invocation_index) index: u32,
) {
    let corner = vec2i(group.xy) * TILE;
    let own = vec2i(i32(index) % TILE, i32(index) / TILE);
    let quiet = even(corner);
    if index == 0u {
        atomicStore(&lowest, u32(LEVELS));
        atomicStore(&highest, 0u);
    }
    workgroupBarrier();
    if !quiet {
        for (var i = i32(index); i < SIDE * SIDE; i += 64) {
            let q = corner - APRON + vec2i(i % SIDE, i / SIDE);
            let k = level_of(alpha_of(q));
            level[i] = k;
            atomicMin(&lowest, k);
            atomicMax(&highest, k);
        }
    }
    workgroupBarrier();
    let low = atomicLoad(&lowest);
    let high = atomicLoad(&highest);
    var reached = low;
    let reach = min(u.reach, APRON);
    for (var k = 1; k <= LEVELS; k++) {
        let at = u32(k);
        let some = !quiet && at > low && at <= high;
        if some {
            for (var i = i32(index); i < 352; i += 64) {
                let x = i % 8 + APRON;
                let y = i / 8;
                var sum = 0.0;
                for (var j = -reach; j <= reach; j++) {
                    sum += select(0.0, bell(j), level[y * SIDE + x + j] >= at);
                }
                line_sum[i] = sum;
            }
        }
        workgroupBarrier();
        if some {
            var sum = 0.0;
            var all = 0.0;
            for (var j = -reach; j <= reach; j++) {
                sum += bell(j) * line_sum[(own.y + APRON + j) * 8 + own.x];
                all += bell(j);
            }
            // (Rounding a level cannot put it above a lower one.)
            if sum > 0.5 * all * all { reached = max(reached, at); }
        }
        workgroupBarrier();
    }
    let p = corner + own;
    if any(p >= u.size) { return; }
    let a = alpha_of(p);
    var r = a;
    if !quiet {
        let was = level_of(a);
        let bottom = f32(reached) / STEP;
        if reached > was {
            r = select(bottom, 1.0, reached == u32(LEVELS));
        } else if reached < was {
            r = select(f32(reached + 1u) / STEP, 0.0, reached == 0u);
        }
    }
    textureStore(out, p, vec4f(vec3f(r), 1.0));
}

// The middle of the frames at `tex1`, `tex2` and `tex3`, each with up to three mattes
// (Chatter Reduction: Smoother).
@compute @workgroup_size(8, 8)
fn middle(@builtin(global_invocation_id) id: vec3u) {
    if beyond(id) { return; }
    let p = vec2i(id.xy);
    var v = array<f32, 9>();
    let a = textureLoad(tex1, p, 0);
    let b = textureLoad(tex2, p, 0);
    let c = textureLoad(tex3, p, 0);
    v[0] = a.x; v[1] = a.y; v[2] = a.z;
    v[3] = b.x; v[4] = b.y; v[5] = b.z;
    v[6] = c.x; v[7] = c.y; v[8] = c.z;
    let n = i32(u.how.y);
    for (var i = 0; i <= n / 2; i++) {
        for (var j = i + 1; j < n; j++) {
            let low = min(v[i], v[j]);
            v[j] = max(v[i], v[j]);
            v[i] = low;
        }
    }
    textureStore(out, id.xy, vec4f(vec3f(v[n / 2]), 1.0));
}
// Puts the matte of a frame into channel `how.z` of a stack.
@compute @workgroup_size(8, 8)
fn stack(@builtin(global_invocation_id) id: vec3u) {
    if beyond(id) { return; }
    let p = vec2i(id.xy);
    var c = textureLoad(tex2, p, 0);
    if u.how.z == 0u { c = vec4f(0.0); }
    var a = 0.0;
    if u.how.y == 0u { a = alpha_of(p); } else { a = other_alpha(vec2f(p + u.area.xy) + 0.5); }
    let own = vec4u(0u, 1u, 2u, 3u) == vec4u(u.how.z);
    textureStore(out, id.xy, select(c, vec4f(a), own));
}

// ---- Contrast and Shift Edge ----

fn logistic(x: f32) -> f32 { return 1.0 / (1.0 + exp(-x)); }

// `u.a`: x contrast, y shift (or strength), z which: 0 none, 1 soft, 2 hard, 3 Key Cleaner.
fn shaped(blurred: f32) -> f32 {
    let a = saturate(blurred);
    let contrast = u.a.x;
    let shift = u.a.y;
    switch u32(u.a.z) {
        case 1u: {
            // (49^shift a)^(1 + 16 contrast^2) against 1 - a.
            if a <= 0.0 || a >= 1.0 { return a; }
            let power = 1.0 + 16.0 * contrast * contrast;
            let odds = power * (log(a) + shift * 3.8918203) - log(1.0 - a);
            return logistic(clamp(odds, -40.0, 40.0));
        }
        case 2u: {
            let low = contrast * (1.0 - shift) * 0.5;
            return saturate((a - low) / max(1.0 - contrast, 1e-4));
        }
        case 3u: {
            if contrast <= 0.0 { return a; }
            // The slider is itself a curve: the inverse of one of slope 5.
            let least = 0.07585818;
            let t = least + (1.0 - 2.0 * least) * contrast;
            let slope = 20.0 * (0.5 + 0.2 * log(t / (1.0 - t)));
            let middle = 128.0 / 255.0;
            let from_ = logistic(-slope * middle);
            let to = logistic(slope * (1.0 - middle));
            return saturate((logistic(slope * (a - middle)) - from_) / (to - from_));
        }
        default: { return a; }
    }
}

fn matte_at(p: vec2i) -> f32 {
    let c = textureLoad(tex1, clamp(p, vec2i(0), layer() - 1), 0);
    return shaped(c.x / max(c.w, 1e-6));
}
fn matte_between(p: vec2f) -> f32 {
    let q = p - 0.5;
    let i = vec2i(floor(q));
    let f = q - vec2f(i);
    return mix(
        mix(matte_at(i), matte_at(i + vec2i(1, 0)), f.x),
        mix(matte_at(i + vec2i(0, 1)), matte_at(i + vec2i(1, 1)), f.x),
        f.y);
}

// The matte after contrast, blurred along the motion: `b.y` of it, in `how.y` samples.
@compute @workgroup_size(8, 8)
fn shape(@builtin(global_invocation_id) id: vec3u) {
    if beyond(id) { return; }
    let p = vec2i(id.xy);
    let v = moved(p) * u.b.y;
    var a: f32;
    if dot(v, v) < 0.01 {
        a = matte_at(p);
    } else {
        let n = i32(u.how.y);
        var sum = 0.0;
        for (var i = 0; i < n; i++) {
            sum += matte_between(vec2f(p) + 0.5 + v * ((f32(i) + 0.5) / f32(n) - 0.5));
        }
        a = sum / f32(n);
    }
    textureStore(out, id.xy, vec4f(vec3f(a), 1.0));
}

// ---- Decontaminate Edge Colors ----

// The colour of what is surely inside each cell, and where it is.
@compute @workgroup_size(8, 8)
fn seeds(@builtin(global_invocation_id) id: vec3u) {
    if beyond(id) { return; }
    let first = vec2i(id.xy) * u.cell;
    let last = min(first + u.cell, layer());
    var sum = vec4f(0.0);
    for (var y = first.y; y < last.y; y++) {
        for (var x = first.x; x < last.x; x++) {
            let p = vec2i(x, y);
            let m = matte_at(p);
            if m < u.b.z { continue; }
            let c = source(p);
            if !mixed(m, plain(c.a)) { sum += vec4f(c.rgb, 1.0); }
        }
    }
    textureStore(out, id.xy, vec4f(sum.rgb / max(sum.a, 1.0), min(sum.a, 1.0)));
}
// The nearest cell with a colour: x and y, w 1 if there is one.
@compute @workgroup_size(8, 8)
fn nearest_from(@builtin(global_invocation_id) id: vec3u) {
    if beyond(id) { return; }
    textureStore(out, id.xy, vec4f(vec2f(id.xy), 0.0, textureLoad(tex1, id.xy, 0).a));
}
@compute @workgroup_size(8, 8)
fn nearest(@builtin(global_invocation_id) id: vec3u) {
    if beyond(id) { return; }
    let p = vec2i(id.xy);
    var best = vec4f(0.0);
    var least = 1e9;
    for (var y = -1; y <= 1; y++) {
        for (var x = -1; x <= 1; x++) {
            let q = p + vec2i(x, y) * u.reach;
            if any(q < vec2i(0)) || any(q >= u.size) { continue; }
            let c = textureLoad(tex1, q, 0);
            let d = c.xy - vec2f(p);
            let e = dot(d, d);
            if c.w > 0.0 && e < least {
                least = e;
                best = c;
            }
        }
    }
    textureStore(out, id.xy, best);
}
// That colour, evened out as far as three quarters of the way to it.
@compute @workgroup_size(8, 8)
fn paint(@builtin(global_invocation_id) id: vec3u) {
    if beyond(id) { return; }
    let p = vec2i(id.xy);
    let own = textureLoad(tex1, p, 0);
    if own.w == 0.0 {
        textureStore(out, id.xy, vec4f(0.0));
        return;
    }
    let way = distance(own.xy, vec2f(p)) * 1.5;
    var sum = vec4f(textureLoad(tex2, vec2i(own.xy), 0).rgb, 1.0);
    if way > 0.0 {
        for (var i = 1; i < 32; i++) {
            let r = way * sqrt(f32(i) / 32.0);
            let q = vec2f(p) + r * vec2f(cos(f32(i) * 2.3999632), sin(f32(i) * 2.3999632));
            let c = textureLoad(tex1, clamp(vec2i(round(q)), vec2i(0), u.size - 1), 0);
            if c.w > 0.0 { sum += vec4f(textureLoad(tex2, vec2i(c.xy), 0).rgb, 1.0); }
        }
    }
    textureStore(out, id.xy, sum / sum.w);
}

fn paint_at(p: vec2i) -> vec4f {
    let q = (vec2f(p) + 0.5) / f32(u.cell) - 0.5;
    let i = vec2i(floor(q));
    let f = q - vec2f(i);
    let top = u.region.xy - 1;
    let c = mix(
        mix(textureLoad(tex2, clamp(i, vec2i(0), top), 0), textureLoad(tex2, clamp(i + vec2i(1, 0), vec2i(0), top), 0), f.x),
        mix(textureLoad(tex2, clamp(i + vec2i(0, 1), vec2i(0), top), 0), textureLoad(tex2, clamp(i + vec2i(1, 1), vec2i(0), top), 0), f.x),
        f.y);
    return vec4f(c.rgb / max(c.a, 1e-6), c.a);
}

// ---- The picture ----

// Whether a pixel is not all the subject's nor all of what is behind it: by the matte, and
// with Extend Where Smoothed by the one that came in too.
fn mixed(m: f32, was: f32) -> bool {
    return m > 0.05 && m < u.b.z || (u.how.w & 2u) != 0u && was > 0.002 && was < 0.998;
}

// `how.y`: what is shown: 0 the picture, 1 the region of the edge details, 2 the map of
// what is decontaminated. `how.w`: bit 0 decontaminate, bit 1 Extend Where Smoothed, bit 2
// the map is of `tex4`.
@compute @workgroup_size(8, 8)
fn finish(@builtin(global_invocation_id) id: vec3u) {
    if beyond(id) { return; }
    let p = vec2i(id.xy);
    let c = source(p);
    if u.how.y == 1u {
        var s = textureLoad(tex3, p / u.cell, 0);
        if even(p) { s = vec4f(textureLoad(tex4, p / TILE, 0).x, 0.0, 0.0, 0.0); }
        var rgb = c.rgb;
        if s.y == 1.0 {
            rgb = vec3f(c.r * 0.5 + 0.5, c.r * 0.5 + 0.5, c.b * 0.5);
        } else if s.x == 0.0 {
            rgb = vec3f(c.r * 0.5);
        }
        textureStore(out, p, fx_output(rgb, 1.0, u.how.z));
        return;
    }
    let was = plain(c.a);
    var a = matte_at(p);
    var rgb = c.rgb;
    if u.a.z == 3.0 { a = mix(was, a, u.a.y); }
    if (u.how.w & 1u) != 0u {
        var m = a;
        if (u.how.w & 4u) != 0u {
            let t = textureLoad(tex4, p, 0);
            m = t.x / max(t.w, 1e-6);
        }
        if u.how.y == 2u {
            let shade = select(select(0.0, 100.0 / 255.0, m >= u.b.z), 1.0, mixed(m, was));
            textureStore(out, p, fx_output(vec3f(shade), 1.0, u.how.z));
            return;
        }
        if mixed(m, was) {
            let f = paint_at(p);
            if f.a > 0.0 { rgb = mix(rgb, f.rgb, u.b.w); }
        }
    }
    textureStore(out, p, fx_output(rgb, a, u.how.z));
}
