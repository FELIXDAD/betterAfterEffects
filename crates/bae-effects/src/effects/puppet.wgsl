struct Params {
    input: FxImage,
    roi: vec4i,
    // Tiles per row of `bins`.
    columns: u32,
    count: u32,
    store: u32,
    pad: u32,
}

// A triangle: per corner, where it is (xy) and where it rested (zw), in
// render-grid pixels. The ones further on lie behind.
struct Tri {
    a: vec4f,
    b: vec4f,
    c: vec4f,
}

@group(0) @binding(0) var<uniform> u: Params;
@group(0) @binding(1) var src: texture_2d<f32>;
@group(0) @binding(2) var dst: texture_storage_2d<WORKING_FORMAT, write>;
@group(0) @binding(3) var<storage, read> tris: array<Tri>;
// Per tile (start, count) into the same array, then triangle indices.
@group(0) @binding(4) var<storage, read> bins: array<u32>;

const TILE: u32 = 16u;

@compute @workgroup_size(8, 8)
fn main(@builtin(global_invocation_id) id: vec3u) {
    if any(id.xy >= vec2u(u.roi.zw - u.roi.xy)) { return; }
    let p = vec2f(u.roi.xy + vec2i(id.xy)) + 0.5;
    let tile = (id.y / TILE) * u.columns + id.x / TILE;
    let start = bins[2u * tile];
    let count = bins[2u * tile + 1u];
    var color = vec4f(0.0);
    var seen: array<vec2f, 4>;
    var layers = 0u;
    for (var k = 0u; k < count; k++) {
        let t = tris[bins[start + k]];
        let v0 = t.b.xy - t.a.xy;
        let v1 = t.c.xy - t.a.xy;
        let v2 = p - t.a.xy;
        let den = v0.x * v1.y - v1.x * v0.y;
        if abs(den) < 1e-9 { continue; }
        let s = (v2.x * v1.y - v1.x * v2.y) / den;
        let r = (v0.x * v2.y - v2.x * v0.y) / den;
        let w = 1.0 - s - r;
        if min(min(s, r), w) < -1e-4 { continue; }
        let read_at = t.a.zw * w + t.b.zw * s + t.c.zw * r;
        // Two triangles meet here in an edge: one place of the layer, once.
        var again = false;
        for (var i = 0u; i < min(layers, 4u); i++) {
            again |= distance(seen[i], read_at) < 0.05;
        }
        if again { continue; }
        seen[layers % 4u] = read_at;
        layers++;
        color += fx_bilinear(src, u.input, read_at, false) * (1.0 - color.a);
        // What lies behind shows through what is clear.
        if color.a > 0.999 { break; }
    }
    textureStore(dst, vec2i(id.xy), fx_stored(color, u.store));
}
