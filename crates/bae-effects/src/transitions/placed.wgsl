// Pictures drawn as quadrilaterals on top of each other. Each row of one goes evenly from where
// it is at one edge to where it is at the other, as Premiere's own transitions do it: what looks
// like perspective is none.

struct Piece {
    // The corners in the frame, around it from the top left.
    first: vec4<f32>,
    then: vec4<f32>,
    // Which part of its picture it shows.
    part: vec4<f32>,
}

struct Placed {
    // x0, y0, width, height.
    dst: vec4<i32>,
    goes: vec4<i32>,
    comes: vec4<i32>,
    // Where the first pixel of each is in its texture.
    origins: vec4<u32>,
    // Their alpha: 0 premultiplied, 1 straight, 2 opaque (xy); how the result is written
    // (`Store`, z); how many pieces there are (w).
    modes: vec4<u32>,
    // Where the frame begins (xy); what is behind them (z): 0 nothing, 1 the one that goes, 2 the
    // one that comes; how much there is of the pieces (w).
    frame: vec4<f32>,
    // From where on the pieces, in their order, are of the one that comes (x).
    which: vec4<u32>,
    pieces: array<Piece, PIECES>,
}

@group(0) @binding(0) var<uniform> u: Placed;
@group(0) @binding(1) var tex_goes: texture_2d<f32>;
@group(0) @binding(2) var tex_comes: texture_2d<f32>;
@group(0) @binding(3) var out: texture_storage_2d<WORKING_FORMAT, write>;

fn premultiplied(c: vec4<f32>, mode: u32) -> vec4<f32> {
    if mode == 2u { return vec4(c.rgb, 1.0); }
    if mode == 1u { return vec4(c.rgb * c.a, c.a); }
    return c;
}

fn at(second: bool, p: vec2<i32>) -> vec4<f32> {
    let rect = select(u.goes, u.comes, second);
    let q = p - rect.xy;
    if any(q < vec2(0)) || any(q >= rect.zw) { return vec4(0.0); }
    if second {
        return premultiplied(textureLoad(tex_comes, vec2<u32>(q) + u.origins.zw, 0), u.modes.y);
    }
    return premultiplied(textureLoad(tex_goes, vec2<u32>(q) + u.origins.xy, 0), u.modes.x);
}

// Between the middles of pixels, nothing from beyond `part`.
fn between(second: bool, where_: vec2<f32>, part: vec4<f32>) -> vec4<f32> {
    let q = clamp(where_, part.xy + 0.5, max(part.xy + 0.5, part.zw - 0.5)) - 0.5;
    let first = floor(q + 1e-3);
    let some = max(q - first, vec2(0.0));
    let i = vec2<i32>(first + u.frame.xy);
    let above = mix(at(second, i), at(second, i + vec2(1, 0)), some.x);
    if some.y < 1e-3 { return above; }
    let below = mix(at(second, i + vec2(0, 1)), at(second, i + vec2(1, 1)), some.x);
    return mix(above, below, some.y);
}

// A row of a quadrilateral: from where to where, and what it shows at both ends.
struct Row {
    left: f32,
    right: f32,
    from_: vec2<f32>,
    to: vec2<f32>,
}

fn row_of(piece: Piece, y: f32) -> Row {
    var corners = array<vec2<f32>, 4>(piece.first.xy, piece.first.zw, piece.then.xy, piece.then.zw);
    var shown = array<vec2<f32>, 4>(piece.part.xy, piece.part.zy, piece.part.zw, piece.part.xw);
    var row = Row(1e9, -1e9, vec2(0.0), vec2(0.0));
    for (var i = 0u; i < 4u; i++) {
        let j = (i + 1u) % 4u;
        let a = corners[i];
        let b = corners[j];
        if (a.y <= y) == (b.y <= y) { continue; }
        let t = (y - a.y) / (b.y - a.y);
        let x = mix(a.x, b.x, t);
        let what = mix(shown[i], shown[j], t);
        if x < row.left { row.left = x; row.from_ = what; }
        if x > row.right { row.right = x; row.to = what; }
    }
    return row;
}

@compute @workgroup_size(8, 8)
fn main(@builtin(global_invocation_id) id: vec3<u32>) {
    if any(vec2<i32>(id.xy) >= u.dst.zw) { return; }
    let p = vec2<i32>(id.xy) + u.dst.xy;
    let q = vec2<f32>(p) - u.frame.xy + 0.5;
    var c = vec4(0.0);
    if u.frame.z == 1.0 { c = at(false, p); }
    if u.frame.z == 2.0 { c = at(true, p); }
    for (var i = u.modes.w; i > 0u; i--) {
        let piece = u.pieces[i - 1u];
        let low = min(min(piece.first.xy, piece.first.zw), min(piece.then.xy, piece.then.zw));
        let high = max(max(piece.first.xy, piece.first.zw), max(piece.then.xy, piece.then.zw));
        if any(q < low) || any(q >= high) { continue; }
        let row = row_of(piece, q.y);
        if q.x < row.left || q.x >= row.right { continue; }
        let along = (row.to - row.from_) / max(row.right - row.left, 1e-6);
        let shown = row.from_ + (q.x - row.left) * along;
        // Of a picture made much smaller several places are looked at.
        let next = row_of(piece, clamp(q.y + 1.0, low.y + 1e-3, high.y - 1e-3));
        let down = (next.from_ + (q.x - next.left) * (next.to - next.from_)
            / max(next.right - next.left, 1e-6)) - shown;
        let n = vec2<i32>(clamp(ceil(vec2(length(along), length(down)) - 0.05), vec2(1.0), vec2(4.0)));
        let second = i > u.which.x;
        var sum = vec4(0.0);
        for (var y = 0; y < n.y; y++) {
            for (var x = 0; x < n.x; x++) {
                let off = (vec2(f32(x), f32(y)) + 0.5) / vec2<f32>(n) - 0.5;
                sum += between(second, shown + off.x * along + off.y * down, piece.part);
            }
        }
        c = mix(c, sum / f32(n.x * n.y), u.frame.w);
        break;
    }
    textureStore(out, id.xy, fx_stored(c, u.modes.z));
}
