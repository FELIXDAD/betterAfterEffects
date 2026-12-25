// A layer on a grid: every node has the mean of what it covers.
struct Size {
    map: vec2u,
    nodes: vec2u,
}
@group(0) @binding(0) var<uniform> u: Size;
@group(0) @binding(1) var map: texture_2d<f32>;
@group(0) @binding(2) var means: texture_storage_2d<rgba32float, write>;

@compute @workgroup_size(8, 8)
fn mean(@builtin(global_invocation_id) id: vec3u) {
    if any(id.xy >= u.nodes) { return; }
    let each = vec2f(u.map) / vec2f(u.nodes);
    let low = vec2f(id.xy) * each;
    let high = low + each;
    // (At most 32 pixels each way, evenly.)
    let first = vec2i(floor(low + 1e-3));
    let last = max(vec2i(ceil(high - 1e-3)) - 1, first);
    let apart = max((last - first + 32) / 32, vec2i(1));
    var sum = vec4f(0.0);
    var all = 0.0;
    for (var y = first.y; y <= last.y; y += apart.y) {
        for (var x = first.x; x <= last.x; x += apart.x) {
            let p = vec2i(x, y);
            let covers = clamp(min(vec2f(p) + 1.0, high) - max(vec2f(p), low), vec2f(0.0), vec2f(1.0));
            let part = covers.x * covers.y;
            let c = textureLoad(map, clamp(p, vec2i(0), vec2i(u.map) - 1), 0);
            sum += c * part;
            all += part;
        }
    }
    textureStore(means, id.xy, sum / max(all, 1e-6));
}
