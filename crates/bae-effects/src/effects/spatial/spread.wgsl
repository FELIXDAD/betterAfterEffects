// Whose colour a pixel of a layer with transparent parts has when Unsharp Mask
// blurs it (AE 26.2.1): along each column, then along each row, the colour goes
// to a pixel from the one whose alpha, less one step for every pixel of the
// way, is the most, and that alpha with it. Of several the nearest gives it,
// and of two as near the one before it.
//
// Two passes, `columns` and `rows`. The code each comes with (spread.rs) says how
// many lines an invocation does at a time (`Keys`, `Heights`), in blocks of how
// many pixels (`BLOCK`, `Kept`), and what it reads and writes (`count`,
// `heights`, `store`).
struct Spread {
    // Of what colours are for: the layer's picture and what is around it.
    size: vec2<i32>,
    // Where the first pixel of the picture is in its texture.
    origin: vec2<i32>,
    // Where the picture is in that; around it all is transparent.
    picture: vec4<i32>,
    // Steps from nothing to opaque.
    steps: f32,
}

@group(0) @binding(0) var<uniform> u: Spread;
@group(0) @binding(1) var src: texture_2d<f32>;
// What the columns come to: a pixel's steps above the row they are from.
@group(0) @binding(2) var<storage, read_write> between: array<u32>;
// The column and the row of the pixel it is from.
@group(0) @binding(3) var<storage, read_write> givers: array<u32>;

// A workgroup does a line, each invocation a part of it, a block at a time: what
// an invocation keeps to itself costs more than anything else here, so a block
// is as short as lets a part of a usual line be one.
const PARTS: i32 = 256;
const STRETCHES: i32 = 4;
var<workgroup> until: array<Keys, 256>;
var<workgroup> onward: array<Keys, 256>;
// The best of 16 parts each: for those after them, then for those before.
var<workgroup> sixteenths: array<Keys, 32>;

// What a pixel is worth to those after it and to those before it, above which
// one it is: the greatest is the giver, the nearest of several.
fn to_later(height: Heights, i: i32) -> Keys {
    return (Keys(height + i) << Keys(15u)) | Keys(u32(i));
}
fn to_earlier(height: Heights, i: i32) -> Keys {
    return (Keys(height - i + 32768) << Keys(15u)) | Keys(u32(32767 - i));
}

@compute @workgroup_size(256, 1, 1)
fn main(
    @builtin(workgroup_id) group: vec3<u32>,
    @builtin(local_invocation_index) invocation: u32,
) {
    let line = i32(group.x);
    let part = i32(invocation);
    let span = (count() + PARTS - 1) / PARTS;
    let start = part * span;
    let end = min(start + span, count());

    // The best so far at a few places of the part, whole blocks apart.
    let stretch = BLOCK * ((span + STRETCHES * BLOCK - 1) / (STRETCHES * BLOCK));
    var before: array<Keys, STRETCHES>;
    var own: array<Kept, BLOCK>;
    var left = Keys(0u);
    var right = Keys(0u);
    for (var i = start; i < end; i++) {
        let k = i - start;
        if k % stretch == 0 { before[k / stretch] = left; }
        let height = heights(line, i);
        own[k % BLOCK] = kept(height);
        left = max(left, to_later(height, i));
        right = max(right, to_earlier(height, i));
    }

    // The best before each part, and after it.
    until[part] = left;
    onward[part] = right;
    workgroupBarrier();
    let sixteenth = part / 16;
    var earlier = Keys(0u);
    var later = Keys(0u);
    for (var j = 16 * sixteenth; j < part; j++) { earlier = max(earlier, until[j]); }
    for (var j = part + 1; j < 16 * sixteenth + 16; j++) { later = max(later, onward[j]); }
    if part % 16 == 15 { sixteenths[sixteenth] = max(earlier, left); }
    if part % 16 == 0 { sixteenths[16 + sixteenth] = max(later, right); }
    workgroupBarrier();
    for (var j = 0; j < sixteenth; j++) { earlier = max(earlier, sixteenths[j]); }
    for (var j = sixteenth + 1; j < 16; j++) { later = max(later, sixteenths[16 + j]); }

    if start >= end { return; }
    var best: array<Keys, BLOCK>;
    right = later;
    for (var block = (end - start - 1) / BLOCK; block >= 0; block--) {
        let first = start + block * BLOCK;
        let past = min(first + BLOCK, end);
        if span > BLOCK {
            for (var i = first; i < past; i++) { own[i - first] = kept(heights(line, i)); }
        }
        let place = block * BLOCK / stretch;
        left = max(earlier, before[place]);
        for (var i = start + place * stretch; i < first; i++) {
            left = max(left, to_later(heights(line, i), i));
        }
        for (var i = first; i < past; i++) {
            left = max(left, to_later(unkept(own[i - first]), i));
            best[i - first] = left;
        }
        for (var i = past - 1; i >= first; i--) {
            right = max(right, to_earlier(unkept(own[i - first]), i));
            let one = best[i - first];
            let most = Heights(one >> Keys(15u)) - i;
            let other = Heights(right >> Keys(15u)) - 32768 + i;
            store(
                line,
                i,
                select(one & Keys(32767u), Keys(32767u) - (right & Keys(32767u)), other > most),
                max(most, other),
            );
        }
    }
}
