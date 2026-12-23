fn rank_load(p: vec2<i32>) -> vec4<f32> {
    let rect = bae_rect_input();
    return bae_input_straight(bae_load_input(clamp(p,rect.min,rect.max-1)));
}

fn middle(a: vec4<f32>, b: vec4<f32>, c: vec4<f32>) -> vec4<f32> {
    return max(min(a,b),min(max(a,b),c));
}

fn median3x3(p: vec2<i32>) -> vec4<f32> {
    var low = vec4<f32>(-1e30);
    var high = vec4<f32>(1e30);
    var mid: array<vec4<f32>,3>;
    for (var row=0; row<3; row++) {
        let q = p+vec2<i32>(0,row-1);
        let a=rank_load(q-vec2<i32>(1,0));
        let b=rank_load(q);
        let c=rank_load(q+vec2<i32>(1,0));
        low=max(low,min(a,min(b,c)));
        high=min(high,max(a,max(b,c)));
        mid[u32(row)]=middle(a,b,c);
    }
    return middle(low,middle(mid[0],mid[1],mid[2]),high);
}

fn store_rank(p: vec2<i32>, filtered: vec4<f32>, threshold: f32) {
    let src = rank_load(p);
    let delta = abs(filtered-src);
    let rgb = max(delta.r,max(delta.g,delta.b));
    var c = select(src,filtered,max(rgb,select(0.0,delta.a,params.operate_on_alpha_channel!=0u))>threshold);
    if params.operate_on_alpha_channel == 0u { c.a = src.a; }
    bae_store(p,bae_depth_clamp(bae_premultiply(c)));
}

// Select the middle sample independently in each channel. Counts include
// duplicates. The adjacent real samples also narrow the next search interval.
fn rank_pixel(p: vec2<i32>, threshold: f32, clip: bool) {
    if !bae_in_target(p) { return; }
    let rect = bae_rect_input();
    let r = i32(round(bae_scale(f32(params.radius))));
    let start = select(p - r, max(rect.min, p - r), clip);
    let end = select(p + r + 1, min(rect.max, p + r + 1), clip);
    let size = end - start;
    if r == 1 && all(size == vec2<i32>(3)) {
        store_rank(p, median3x3(p), threshold);
        return;
    }
    let rank = vec4<u32>(u32(size.x * size.y) / 2u);
    var lo = rank_load(p);
    var hi = lo;
    for (var y = start.y; y < end.y; y++) {
        for (var x = start.x; x < end.x; x++) {
            let value = rank_load(vec2<i32>(x, y));
            lo = min(lo, value);
            hi = max(hi, value);
        }
    }
    while any(lo < hi) {
        // If two adjacent floats round up at the midpoint, test the lower one.
        let mid = 0.5 * lo + 0.5 * hi;
        let pivot = select(mid, lo, mid >= hi);
        var count = vec4<u32>(0);
        var below = lo;
        var above = hi;
        for (var y = start.y; y < end.y; y++) {
            for (var x = start.x; x < end.x; x++) {
                let value = rank_load(vec2<i32>(x, y));
                let lower = value <= pivot;
                count += select(vec4<u32>(0), vec4<u32>(1), lower);
                below = select(below, max(below, value), lower);
                above = select(min(above, value), above, lower);
            }
        }
        let upper = count <= rank;
        lo = select(lo, above, upper);
        hi = select(below, hi, upper);
    }
    store_rank(p, lo, threshold);
}

// Wide windows: a workgroup walks a tile of TILE x TILE pixels, right, then
// left a row lower, and so on, with a histogram of the window around the
// pixel it is at. A step takes one column (or row) in and one out, and the
// middle moves a few bins, where rank_pixel reads the whole window some twenty
// times. A bin also has the sum of how far into it its samples are; the result
// is their mean in the middle bin. A bin is a level of 8 bits, so 8-bit
// pictures give the exact median, 16-bit ones one within half a level. In 32 bpc
// the tile is walked again with all the bins between the least and the most of
// its medians.
const TILE: i32 = 16;
const LANES: u32 = 256u;
const BINS: u32 = 480u;
// Parts of a bin: 511 x 511 samples of them fit 32 bits.
const PARTS: f32 = 4096.0;

var<workgroup> counts: array<atomic<u32>, 1920>;
var<workgroup> rests: array<atomic<u32>, 1920>;
// The bin the middle is in, and how many samples are before that bin.
var<workgroup> middle_bin: array<u32, 4>;
var<workgroup> before: array<atomic<u32>, 4>;
var<workgroup> found: array<f32, 4>;
// Where the first bin starts, how wide a bin is, and between which places the
// medians of the tile are.
var<workgroup> bins_from: vec4<f32>;
var<workgroup> bin_width: vec4<f32>;
var<workgroup> least: array<f32, 4>;
var<workgroup> most: array<f32, 4>;

// Where values are among the bins of the first walk, and the value at a place.
// In 32 bpc 12 bins are for each doubling of 1 + |v|, 20 of them up and down.
fn to_place(v: vec4<f32>) -> vec4<f32> {
    if (frame.flags & BAE_FRAME_FLOAT) == 0u {
        return saturate(v) * f32(BINS - 1u);
    }
    let place = 240.0 + 12.0 * sign(v) * log2(1.0 + abs(v));
    return clamp(place, vec4<f32>(0.0), vec4<f32>(f32(BINS) - 0.001));
}

fn from_place(place: f32) -> f32 {
    if (frame.flags & BAE_FRAME_FLOAT) == 0u { return place / f32(BINS - 1u); }
    let q = place - 240.0;
    return sign(q) * (exp2(abs(q) / 12.0) - 1.0);
}

fn channels() -> u32 { return select(3u, 4u, params.operate_on_alpha_channel != 0u); }

// The sample at `p` comes into the window, or leaves it. The first bin starts
// at `bins_at` and `per_place` of them are as wide as one of the first walk.
fn tally(p: vec2<i32>, bins_at: vec4<f32>, per_place: vec4<f32>, clip: bool, leaves: bool) {
    if clip && !bae_rect_contains(bae_rect_input(), p) { return; }
    var place = to_place(rank_load(p));
    if (frame.flags & BAE_FRAME_FLOAT) != 0u { place = (place - bins_at) * per_place; }
    let bins = vec4<u32>(max(place, vec4<f32>(0.0)));
    let parts = vec4<u32>(fract(place) * PARTS);
    for (var c = 0u; c < channels(); c++) {
        let bin = bins[c];
        let under = place[c] < 0.0;
        let lower = under || bin < middle_bin[c];
        let inside = !under && bin < BINS;
        let at = c * BINS + min(bin, BINS - 1u);
        if leaves {
            if inside {
                atomicSub(&counts[at], 1u);
                atomicSub(&rests[at], parts[c]);
            }
            if lower { atomicSub(&before[c], 1u); }
        } else {
            if inside {
                atomicAdd(&counts[at], 1u);
                atomicAdd(&rests[at], parts[c]);
            }
            if lower { atomicAdd(&before[c], 1u); }
        }
    }
}

// Moves channel `c`'s middle to the sample of `rank`.
fn settle(c: u32, rank: u32, bins_at: vec4<f32>, per_place: vec4<f32>) {
    var bin = middle_bin[c];
    var under = atomicLoad(&before[c]);
    var here = atomicLoad(&counts[c * BINS + bin]);
    for (var i = 0u; i < BINS; i++) {
        if under > rank && bin > 0u {
            bin -= 1u;
            here = atomicLoad(&counts[c * BINS + bin]);
            under -= here;
        } else if under + here <= rank && bin + 1u < BINS {
            under += here;
            bin += 1u;
            here = atomicLoad(&counts[c * BINS + bin]);
        } else {
            break;
        }
    }
    middle_bin[c] = bin;
    atomicStore(&before[c], under);
    let parts = f32(atomicLoad(&rests[c * BINS + bin])) / f32(max(here, 1u));
    if (frame.flags & BAE_FRAME_FLOAT) == 0u {
        found[c] = from_place(f32(bin) + parts / PARTS);
        return;
    }
    let width = 1.0 / per_place[c];
    let start = bins_at[c] + f32(bin) * width;
    least[c] = min(least[c], start);
    most[c] = max(most[c], start + width);
    found[c] = from_place(start + parts / PARTS * width);
}

fn walk(step: i32) -> vec2<i32> {
    let row = step / TILE;
    let along = step % TILE;
    return vec2<i32>(select(along, TILE - 1 - along, (row & 1) == 1), row);
}

// Walks the tile that starts at `first`; the `last` time it stores the medians.
fn walk_tile(first: vec2<i32>, r: i32, lane: u32, threshold: f32, clip: bool, bins_at: vec4<f32>, per_place: vec4<f32>, last: bool) {
    let side = u32(2 * r + 1);
    let rect = bae_rect_input();
    for (var i = lane; i < side * side; i += LANES) {
        tally(first - r + vec2<i32>(vec2<u32>(i % side, i / side)), bins_at, per_place, clip, false);
    }
    // A number Windows' shader compiler cannot know: it runs a loop of a known
    // length ahead, for minutes here.
    let steps = select(0, TILE * TILE, frame.target_rect.max.x > frame.target_rect.min.x);
    for (var step = 0; step < steps; step++) {
        let p = first + walk(step);
        if step > 0 {
            let to = walk(step) - walk(step - 1);
            let line = abs(to.yx);
            for (var i = lane; i < side; i += LANES) {
                let q = p + line * (i32(i) - r);
                tally(q + to * r, bins_at, per_place, clip, false);
                tally(q - to * (r + 1), bins_at, per_place, clip, true);
            }
        }
        workgroupBarrier();
        if lane < channels() {
            let start = select(p - r, max(rect.min, p - r), clip);
            let end = select(p + r + 1, min(rect.max, p + r + 1), clip);
            let size = max(end - start, vec2<i32>(0));
            settle(lane, u32(size.x * size.y) / 2u, bins_at, per_place);
        }
        workgroupBarrier();
        if lane == 0u && last && bae_in_target(p) {
            store_rank(p, vec4<f32>(found[0], found[1], found[2], found[3]), threshold);
        }
    }
}

// Empties the histograms (the manifest says they are not cleared for us).
fn clear(lane: u32) {
    if lane < 4u {
        least[lane] = f32(BINS);
        most[lane] = 0.0;
        found[lane] = 0.0;
        middle_bin[lane] = 0u;
        atomicStore(&before[lane], 0u);
    }
    for (var i = lane; i < 4u * BINS; i += LANES) {
        atomicStore(&counts[i], 0u);
        atomicStore(&rests[i], 0u);
    }
    workgroupBarrier();
}

// The bins of the next walk: between the least and the most of the medians.
fn narrow(lane: u32) {
    workgroupBarrier();
    if lane == 0u {
        let low = vec4<f32>(least[0], least[1], least[2], least[3]);
        let high = vec4<f32>(most[0], most[1], most[2], most[3]);
        bins_from = low;
        bin_width = max(high - low, vec4<f32>(1e-6)) / f32(BINS);
    }
    workgroupBarrier();
    clear(lane);
}

fn rank_tile(id: vec3<u32>, tile: vec3<u32>, lane: u32, threshold: f32, clip: bool) {
    let r = i32(round(bae_scale(f32(params.radius))));
    let hdr = (frame.flags & BAE_FRAME_FLOAT) != 0u;
    if r <= select(5, 10, hdr) {
        rank_pixel(frame.target_rect.min + vec2<i32>(id.xy), threshold, clip);
        return;
    }
    let first = frame.target_rect.min + vec2<i32>(tile.xy) * TILE;
    clear(lane);
    walk_tile(first, r, lane, threshold, clip, vec4<f32>(0.0), vec4<f32>(1.0), !hdr);
    if !hdr { return; }
    narrow(lane);
    walk_tile(first, r, lane, threshold, clip, bins_from, 1.0 / bin_width, true);
}
