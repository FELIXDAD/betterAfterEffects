// Half the size: a cell is the average of its share of the size before, 1/2
// of it with 1/4 of each neighbour's. Beyond the image there is nothing.
struct BlurLevel {
    source: FxImage,
    before: vec4i,
    rect: vec4i,
    before_cells: vec2i,
    cells: vec2i,
    layer: vec2i,
    // Where the size before starts (the layer itself: -1), and this one.
    at: vec2i,
}

@group(0) @binding(0) var<uniform> u: BlurLevel;
@group(0) @binding(1) var input_tex: texture_2d<f32>;
@group(0) @binding(2) var output_tex: texture_storage_2d<WORKING_FORMAT, write>;

fn before(p: vec2i) -> vec4f {
    if u.at.x < 0 {
        let q = vec2i(floor((vec2f(p + u.layer) + 0.5 - u.source.origin) * u.source.scale));
        return fx_load(input_tex, u.source, q, false);
    }
    if any(p < u.before.xy) || any(p >= u.before.zw) { return vec4f(0.0); }
    return textureLoad(input_tex, p - u.before.xy + vec2i(0, u.at.x), 0);
}

// How much of a cell is before `t`, counted in cells from its neighbour's start.
fn share(t: vec2f) -> vec2f {
    let x = clamp(t, vec2f(0.0), vec2f(3.0));
    return 0.25 * (x + clamp(x - 1.0, vec2f(0.0), vec2f(1.0)));
}

@compute @workgroup_size(8, 8)
fn main(@builtin(global_invocation_id) id: vec3u) {
    let cell = u.rect.xy + vec2i(id.xy);
    if any(cell >= u.rect.zw) { return; }
    // The size before has 2 or 2 + 1 / cells pixels to a cell. The cell before
    // starts at a whole pixel and a rest.
    let step = vec2f(u.before_cells) / vec2f(u.cells);
    let extra = (cell - 1) * (u.before_cells - 2 * u.cells);
    let turns = vec2i(floor(vec2f(extra) / vec2f(u.cells)));
    let first = 2 * (cell - 1) + turns;
    let rest = vec2f(extra - turns * u.cells) / vec2f(u.cells);
    let last = vec2i(ceil(3.0 * step + rest));
    var sum = vec4f(0.0);
    for (var y = 0; y < last.y; y++) {
        for (var x = 0; x < last.x; x++) {
            let lo = vec2f(vec2i(x, y)) - rest;
            let w = share((lo + 1.0) / step) - share(lo / step);
            sum += w.x * w.y * before(first + vec2i(x, y));
        }
    }
    textureStore(output_tex, vec2i(id.xy) + vec2i(0, u.at.y), sum);
}
