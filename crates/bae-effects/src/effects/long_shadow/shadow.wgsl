// The shadow of `long_shadow`: a pixel's is the sum of the alphas at evenly spaced places
// from it towards the light, at most 1. Most pixels lie where that sum is known without
// adding it up: where none of those places has any alpha, or enough are inside a shape.
//
//  tiles   the least and the most alpha in each 8 x 8 pixels of the picture
//  around  the same over 3 x 3 of them, which hold all that eight pixels in a row read
//          in a group of samples
//  march   for each 8 x 8 pixels of the result, which groups of samples find any alpha,
//          and whether every pixel's sum reaches 1
//  draw    the picture over its shadow, adding up those groups where it does not
//
// Rectangles are x0, y0, width, height in pixels of the layer.

struct Shadow {
    dst: vec4<i32>,
    src: vec4<i32>,
    // Where pixel (0, 0) of the picture is in its texture (xy); its alpha: 0
    // premultiplied, 1 straight, 2 opaque (z); how the result is written (`Store`, w).
    origin: vec4<u32>,
    // The picture's tiles each way (xy); samples (z), and how many a group has (w).
    counts: vec4<i32>,
    // Sample j of a pixel, from 1 on, is at the pixel - xy - j * zw.
    way: vec4<f32>,
    // A sample's weight is x of what j * y leaves of 1, if any; the shadow's opacity (z).
    fall: vec4<f32>,
    color: vec4<f32>,
}

@group(0) @binding(0) var<uniform> u: Shadow;
@group(0) @binding(1) var picture: texture_2d<f32>;
@group(0) @binding(2) var linear_clamp: sampler;
@group(0) @binding(3) var out: texture_storage_2d<WORKING_FORMAT, write>;
// (Least, most.)
@group(0) @binding(4) var<storage, read_write> tiles: array<vec2<f32>>;
@group(0) @binding(5) var<storage, read_write> around: array<vec2<f32>>;
@group(0) @binding(6) var<storage, read_write> spans: array<u32>;

const TILE: i32 = 8;
// A tile of the result: whether all of it is as dark as it gets; then a bit for each group
// that finds alpha; then one for each that finds about the same all the way.
const WORDS: i32 = 12;
const SPAN: i32 = 25;
// (How much it may differ there. One sample half way between two stands for both then, where
// they are no more than a pixel apart.)
const EVEN: f32 = 0.1;

// The alpha of pixel `q` of the picture, which has it.
fn alpha(q: vec2<i32>) -> f32 {
    if u.origin.z == 2u { return 1.0; }
    return textureLoad(picture, vec2<u32>(q) + u.origin.xy, 0).a;
}

@compute @workgroup_size(8, 8)
fn tiles_of(@builtin(global_invocation_id) id: vec3<u32>) {
    let tile = vec2<i32>(id.xy);
    if any(tile >= u.counts.xy) { return; }
    let first = tile * TILE;
    let end = min(first + TILE, u.src.zw);
    // What a tile at the edge has beside the picture is nothing.
    var least = select(0.0, 1.0, all(end == first + TILE));
    var most = 0.0;
    for (var y = first.y; y < end.y; y++) {
        for (var x = first.x; x < end.x; x++) {
            let a = alpha(vec2(x, y));
            least = min(least, a);
            most = max(most, a);
        }
    }
    tiles[tile.y * u.counts.x + tile.x] = vec2(least, most);
}

// (From two tiles before the first on: those have some of the picture around them.)
@compute @workgroup_size(8, 8)
fn around_of(@builtin(global_invocation_id) id: vec3<u32>) {
    let size = u.counts.xy + 2;
    let at = vec2<i32>(id.xy);
    if any(at >= size) { return; }
    var both = vec2(1.0, 0.0);
    for (var y = at.y - 2; y <= at.y; y++) {
        for (var x = at.x - 2; x <= at.x; x++) {
            if x < 0 || y < 0 || x >= u.counts.x || y >= u.counts.y {
                both.x = 0.0;
                continue;
            }
            let tile = tiles[y * u.counts.x + x];
            both = vec2(min(both.x, tile.x), max(both.y, tile.y));
        }
    }
    around[at.y * size.x + at.x] = both;
}

fn weight(j: f32) -> f32 {
    return u.fall.x * max(0.0, 1.0 - j * u.fall.y);
}

@compute @workgroup_size(8, 8)
fn march(@builtin(global_invocation_id) id: vec3<u32>) {
    let count = (u.dst.zw + TILE - 1) / TILE;
    let tile = vec2<i32>(id.xy);
    if any(tile >= count) { return; }
    let at = (tile.y * count.x + tile.x) * SPAN;
    var some: array<u32, 12>;
    var even: array<u32, 12>;
    let size = u.counts.xy + 2;
    let corner = vec2<f32>(u.dst.xy + tile * TILE - u.src.xy) - u.way.xy;
    // Which samples can be in the picture at all.
    var near = 1.0;
    var far = f32(u.counts.z);
    for (var axis = 0; axis < 2; axis++) {
        let v = u.way[axis + 2];
        // From where on, and up to where, this tile less j * v touches the picture.
        let low = corner[axis] - f32(u.src[axis + 2]);
        let high = corner[axis] + f32(TILE);
        if abs(v) < 1e-5 {
            if low - 1.0 > 0.0 || high + 1.0 < 0.0 { far = 0.0; }
        } else {
            let ends = vec2(low, high) / v;
            near = max(near, floor(min(ends.x, ends.y)) - 2.0);
            far = min(far, ceil(max(ends.x, ends.y)) + 2.0);
        }
    }
    let close = dot(u.way.zw, u.way.zw) < 1.01;
    var sum = 0.0;
    var full = 0u;
    let group = u.counts.w;
    if far >= near {
        let last = (i32(far) - 1) / group;
        for (var k = (i32(near) - 1) / group; k <= last; k++) {
            let first = f32(k * group + 1);
            let end = f32(min((k + 1) * group, u.counts.z));
            // The first pixel these samples read.
            let a = corner - first * u.way.zw;
            let b = corner - end * u.way.zw;
            let lowest = vec2<i32>(floor(min(a, b)));
            let t = (lowest >> vec2(3u)) + 2;
            if any(t < vec2(0)) || any(t >= size) { continue; }
            let both = around[t.y * size.x + t.x];
            if both.y <= 0.0 { continue; }
            let bit = 1u << (u32(k) & 31u);
            some[k >> 5u] |= bit;
            if close && both.y - both.x < EVEN { even[k >> 5u] |= bit; }
            // Each of the samples adds no less than this.
            sum += both.x * weight(end) * (end - first + 1.0);
            if sum >= 1.0 {
                full = 1u;
                break;
            }
        }
    }
    spans[at] = full;
    for (var i = 0; i < WORDS; i++) {
        spans[at + 1 + i] = some[i];
        spans[at + 1 + WORDS + i] = even[i];
    }
}

// The alpha of the picture at `p` (pixel centres are whole numbers), nothing around it.
fn sampled(p: vec2<f32>) -> f32 {
    let size = vec2<f32>(u.src.zw);
    let q = clamp(p, vec2(0.0), size - 1.0);
    let inside = max(vec2(0.0), 1.0 - abs(p - q));
    let share = inside.x * inside.y;
    if share == 0.0 || u.origin.z == 2u { return share; }
    let uv = (q + 0.5 + vec2<f32>(u.origin.xy)) / vec2<f32>(textureDimensions(picture));
    return textureSampleLevel(picture, linear_clamp, uv, 0.0).a * share;
}

fn shadow(id: vec2<i32>) -> f32 {
    let count = (u.dst.z + TILE - 1) / TILE;
    let at = ((id.y >> 3u) * count + (id.x >> 3u)) * SPAN;
    if spans[at] != 0u { return 1.0; }
    let place = vec2<f32>(id + u.dst.xy - u.src.xy) - u.way.xy;
    let group = u.counts.w;
    var sum = 0.0;
    for (var i = 0; i < WORDS; i++) {
        var word = spans[at + 1 + i];
        let even = spans[at + 1 + WORDS + i];
        while word != 0u {
            let bit = countTrailingZeros(word);
            let k = i32(bit) + i * 32;
            word &= word - 1u;
            var first = f32(k * group + 1);
            let end = f32(min((k + 1) * group, u.counts.z));
            var apart = 1.0;
            if ((even >> bit) & 1u) != 0u {
                // (A last one that has no other is itself.)
                if ((i32(end - first) + 1) & 1) != 0 {
                    sum += weight(end) * sampled(place - end * u.way.zw);
                }
                apart = 2.0;
                first += 0.5;
            }
            for (var j = first; j <= end; j += apart) {
                sum += apart * weight(j) * sampled(place - j * u.way.zw);
            }
            if sum >= 1.0 { return 1.0; }
        }
    }
    return sum;
}

@compute @workgroup_size(8, 8)
fn draw(@builtin(global_invocation_id) id: vec3<u32>) {
    let at = vec2<i32>(id.xy);
    if any(at >= u.dst.zw) { return; }
    let q = at + u.dst.xy - u.src.xy;
    var c = vec4(0.0);
    if all(q >= vec2(0)) && all(q < u.src.zw) {
        c = textureLoad(picture, vec2<u32>(q) + u.origin.xy, 0);
        if u.origin.z == 2u { c.a = 1.0; }
        if u.origin.z == 1u { c = vec4(c.rgb * c.a, c.a); }
    }
    let left = 1.0 - c.a;
    if left > 0.0 {
        let a = shadow(at) * u.fall.z * left;
        c += vec4(u.color.rgb * a, a);
    }
    textureStore(out, id.xy, fx_stored(c, u.origin.w));
}
