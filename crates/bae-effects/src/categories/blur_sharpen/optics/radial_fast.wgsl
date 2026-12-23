// CC Radial Fast Blur (AE 26.2.1). A pixel takes from the one before it on the way
// from the centre: one step nearer along the longer of its two distances, between two
// neighbours along the other. Standard always takes, Brightest and Darkest only from
// what is brighter or darker.
//
// The pixels as far from the centre along the longer axis are a line of one of four
// quarters: right, left, below and above. Every line needs the one before it, so a
// pass does RINGS of them, a workgroup a stretch of TILE pixels of each: it starts as
// many pixels nearer the middle as the lines can come from.
struct Fast {
    // The source in its texture, and in the field all this is about.
    origin: vec2i,
    place: vec2i,
    size: vec2i,
    field: vec2i,
    // What is drawn of the field.
    out: vec4i,
    // The centre's pixel, and how far past it the centre is (`past`): apart, for a part
    // of the picture to come out as in the whole of it.
    center: vec2i,
    // How much a pixel takes far from the centre, and the pixels of the layer in one.
    keep: f32,
    steps: i32,
    // The passes before this one; the first stretch of the columns and of the rows.
    block: i32,
    zoom: i32,
    first: vec2i,
    store: u32,
    stride: i32,
    past: vec2f,
}
@group(0) @binding(0) var<uniform> u: Fast;
@group(0) @binding(1) var src: texture_2d<f32>;
@group(0) @binding(2) var out: texture_storage_2d<WORKING_FORMAT, write>;
// The last line of each quarter, before this pass and after it.
@group(0) @binding(3) var<storage, read_write> lines: array<vec4f>;

const RINGS: i32 = 64;
const TILE: i32 = 64;
const LANES: i32 = 128;
var<workgroup> ring: array<array<vec4f, 128>, 2>;

fn load(p: vec2i) -> vec4f {
    let q = p - u.place;
    if any(q < vec2i(0)) || any(q >= u.size) { return vec4f(0.0); }
    return textureLoad(src, u.origin + q, 0);
}
fn save(p: vec2i, c: vec4f) {
    if any(p < u.out.xy) || any(p >= u.out.zw) { return; }
    textureStore(out, p - u.out.xy, fx_stored(c, u.store));
}
// How much of its colour a pixel `m` from the centre has from the one before it.
fn taken(m: f32) -> f32 {
    var k = u.keep;
    for (var i = 0; i < u.steps; i++) {
        let away = 1.41421356 * max(0.0, m * f32(u.steps) - f32(i) - 1.0);
        k *= away / (1.0 + away);
    }
    return k;
}

@compute @workgroup_size(128)
fn main(@builtin(workgroup_id) group: vec3u, @builtin(local_invocation_index) invocation: u32) {
    let lane = i32(invocation);
    let quarter = i32(group.y);
    // Along x first, and back towards 0.
    let level = quarter < 2;
    let back = (quarter & 1) == 1;
    let middle = select(u.center.yx, u.center.xy, level);
    let past = select(u.past.yx, u.past.xy, level);
    let span = select(u.field.yx, u.field.xy, level);
    // The lines start at the pixel before the centre or after it, `short` of it.
    let after = back && past.x > 0.0;
    let start = middle.x + select(0, 1, after);
    let short = select(past.x, 1.0 - past.x, after);
    let tile = TILE * (select(u.first.x, u.first.y, level) + i32(group.x));
    let low = select(tile, tile - TILE, tile > middle.y);
    let row = low + lane;
    let off = f32(row - middle.y) - past.y;
    let far = abs(off);
    let inward = clamp(lane - i32(sign(off)), 0, LANES - 1);
    let mine = row >= tile && row < tile + TILE && row < span.y;
    let there = row >= 0 && row < span.y;
    let line = 4 * u.stride * (u.block & 1) + u.stride * quarter + row;
    var last = vec4f(0.0);
    if u.block > 0 && there { last = lines[line]; }
    ring[0][lane] = last;
    if u.block == 0 && quarter == 0 && mine && off == 0.0 && short == 0.0 {
        // The one in the middle is what is left of it and above it.
        let p = u.center;
        save(p, 0.5 * (load(p - vec2i(1, 0)) + load(p - vec2i(0, 1))));
    }
    workgroupBarrier();

    for (var i = 0; i < RINGS; i++) {
        let now = i & 1;
        let r = RINGS * u.block + i + 1;
        let m = f32(r) - short;
        let x = start + select(r, -r, back);
        let p = select(vec2i(row, x), vec2i(x, row), level);
        let c = load(p);
        let before = mix(ring[now][lane], ring[now][inward], min(1.0, far / m));
        var takes = far <= m + 1.0;
        let more = dot(before.rgb - c.rgb, vec3f(1.0));
        if u.zoom == 2 { takes = takes && more > 0.0; }
        if u.zoom == 3 { takes = takes && more < 0.0; }
        var next = c;
        if takes { next = mix(c, before, taken(m)); }
        workgroupBarrier();
        ring[1 - now][lane] = next;
        // The diagonals are of the quarters to the sides.
        if mine && (far < m || (level && far == m)) { save(p, next); }
        workgroupBarrier();
    }
    if mine { lines[4 * u.stride * (1 - (u.block & 1)) + u.stride * quarter + row] = ring[0][lane]; }
}
