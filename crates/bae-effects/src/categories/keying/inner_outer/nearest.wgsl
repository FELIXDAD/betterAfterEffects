// Which certain pixel each uncertain one takes its colours from: what `nearest` in field.rs
// finds in two sweeps over the rows, found along lines that go on side by side.
//
// A way is made of steps to the side and across a corner, and the steps of a sweep can be
// taken in any order. The sweeps ask the neighbours in turn, and of equal ways take the first:
// so of all the shortest ways the one that makes the steps asked first as early as it can. A
// line of steps of one kind after another, the last asked first, comes to the same (`sweeps`
// in nearest.rs; proven pixel by pixel against `nearest`).
struct Sweep {
    // The pixels that are looked at, the first of them on the layer, and the layer's.
    size: vec2i,
    at: vec2i,
    layer: vec2i,
    // The neighbour that is asked, and the one across a corner that would be asked before.
    look: vec2i,
    corner: vec2i,
    step: u32,
    // Whether this is the way back up: what the way down has found goes first.
    after: u32,
    // How many squares are in a row.
    squares: i32,
    pad: i32,
}
@group(0) @binding(0) var<storage, read> u: Sweep;
@group(0) @binding(1) var kinds: texture_2d_array<u32>;
// By square of pixels: whether any way passes there.
@group(0) @binding(2) var<storage, read> needed: array<u32>;
// The length of a way to the foreground in the lower half, to the background in the upper.
@group(0) @binding(3) var<storage, read_write> ways: array<u32>;
@group(0) @binding(4) var<storage, read_write> down: array<u32>;
// Where they lead on the layer: x in the lower half, y in the upper.
@group(0) @binding(5) var<storage, read_write> fore: array<u32>;
@group(0) @binding(6) var<storage, read_write> back: array<u32>;
@group(0) @binding(7) var places: texture_storage_2d<rgba16uint, write>;

// (`INSIDE`, `OUTSIDE`, `MARK`, `MARGIN`, `CORNER` and `SQUARE` in field.rs.)
const INSIDE: u32 = 1u;
const OUTSIDE: u32 = 2u;
const MARK: u32 = 0x8000u;
const MARGIN: i32 = 2;
const CORNER: u32 = 7u;
const SQUARE: i32 = 16;
const FAR: u32 = 0xffffu;

fn on_layer(p: vec2i) -> u32 {
    let q = u.at + p;
    return u32(q.x) | (u32(q.y) << 16u);
}

@compute @workgroup_size(8, 8)
fn begin(@builtin(global_invocation_id) id: vec3u) {
    let p = vec2i(id.xy);
    if any(p >= u.size) { return; }
    let kind = textureLoad(kinds, p, 0, 0).x;
    let i = p.x + p.y * u.size.x;
    ways[i] = select(FAR, 0u, (kind & INSIDE) != 0u)
        | (select(FAR, 0u, (kind & OUTSIDE) != 0u) << 16u);
    let here = on_layer(p);
    fore[i] = here;
    back[i] = here;
}

fn both(way: u32) -> vec2u { return vec2u(way & 0xffffu, way >> 16u); }
fn further(way: vec2u, by: u32) -> vec2u {
    return select(way + vec2u(by), vec2u(0x20000u), way == vec2u(FAR));
}
// How many steps `go` leads from `v` before it leaves what is `size` long.
fn room(v: i32, go: i32, size: i32) -> i32 {
    if go == 0 { return 0x7fffffff; }
    return select(v + 1, size - v, go > 0);
}
// The outermost pixels of the layer: ways begin there, but none leads through.
fn margin(q: vec2i) -> bool {
    return any(q < vec2i(MARGIN)) || any(q >= u.layer - vec2i(MARGIN));
}

// One line, from the end where nothing is asked any more.
@compute @workgroup_size(64)
fn sweep(@builtin(global_invocation_id) id: vec3u) {
    let go = -u.look;
    let n = i32(id.x);
    let end = select(u.size - vec2i(1), vec2i(0), go >= vec2i(0));
    var p = vec2i(end.x, n);
    if go.y != 0 {
        p = vec2i(n, end.y);
        if go.x != 0 && n >= u.size.x {
            p = vec2i(end.x, end.y + go.y * (n - u.size.x + 1));
        }
    }
    if any(p < vec2i(0)) || any(p >= u.size) { return; }
    let stride = go.x + go.y * u.size.x;
    let across = u.corner.x + u.corner.y * u.size.x;
    let has_corner = any(u.corner != vec2i(0));
    var i = p.x + p.y * u.size.x;
    var left = min(room(p.x, go.x, u.size.x), room(p.y, go.y, u.size.y));
    // The way of the pixel before, and where it leads: known once a way goes on from there.
    var way = vec2u(FAR);
    var before = vec2i(i);
    var place = vec2u(0u);
    var known = vec2<bool>(false);
    while left > 0 {
        let within = p % SQUARE;
        let square = p / SQUARE;
        let run = min(left, min(room(within.x, go.x, SQUARE), room(within.y, go.y, SQUARE)));
        if needed[square.x + square.y * u.squares] == 0u {
            way = vec2u(FAR);
        } else {
            for (var k = 0; k < run; k++) {
                let here = i + k * stride;
                let at = p + go * k;
                let own = both(ways[here]);
                if margin(u.at + at) {
                    way = own;
                    before = vec2i(here);
                    known = vec2<bool>(false);
                    continue;
                }
                // What this one has goes first if it is no longer than that of the way down
                // (or none at all); then the step; of equal ones then what the lines before
                // have brought.
                var limit = vec2u(0x10000u);
                if u.after != 0u { limit = both(down[here]); }
                let next = further(way, u.step);
                var takes = (next <= own) & (next < limit);
                // Beside the outermost pixels a way can begin across the corner, and by no
                // other step: that goes before this one.
                var begins = vec2<bool>(false);
                let c = at + u.corner;
                if has_corner && all(c >= vec2i(0)) && all(c < u.size) && margin(u.at + c) {
                    let first = further(both(ways[here + across]), CORNER);
                    begins = (first <= own) & (first < limit) & (first <= next);
                    takes = takes & !begins;
                    place = select(place, vec2u(on_layer(c)), begins);
                    known = known | begins;
                }
                let best = select(select(own, next, takes), vec2u(CORNER), begins);
                if takes.x && !known.x { place.x = fore[before.x]; known.x = true; }
                if takes.y && !known.y { place.y = back[before.y]; known.y = true; }
                if takes.x || begins.x {
                    fore[here] = place.x;
                } else {
                    before.x = here;
                    known.x = false;
                }
                if takes.y || begins.y {
                    back[here] = place.y;
                } else {
                    before.y = here;
                    known.y = false;
                }
                if any(takes | begins) { ways[here] = best.x | (best.y << 16u); }
                way = best;
            }
        }
        p += go * run;
        i += stride * run;
        left -= run;
    }
}

@compute @workgroup_size(8, 8)
fn finish(@builtin(global_invocation_id) id: vec3u) {
    let p = vec2i(id.xy);
    if any(p >= u.size) { return; }
    let kind = textureLoad(kinds, p, 0, 0).x;
    let i = p.x + p.y * u.size.x;
    let f = both(fore[i]) | vec2u(select(0u, MARK, (kind & INSIDE) != 0u), 0u);
    let b = both(back[i]) | vec2u(select(0u, MARK, (kind & OUTSIDE) != 0u), 0u);
    textureStore(places, p, vec4u(f, b));
}
