struct Overlay {
    image: FxImage,
    origin: vec2i,
    count: u32,
    store: u32,
    // Position, color bits, size.
    points: array<vec4f, 1024>,
}
@group(0) @binding(0) var<uniform> settings: Overlay;
@group(0) @binding(1) var source: texture_2d<f32>;
@group(0) @binding(2) var dest: texture_storage_2d<WORKING_FORMAT, write>;
// A bit for each point whose mark may touch the tile: they are drawn in the
// points' order, whichever lane finds them first.
var<workgroup> nearby: array<atomic<u32>, 32>;

// The mark of `bae_model::effect::camera_tracks` (BAR, EDGE).
const BAR = vec3f(6.4, 12.2, 2.0);
const EDGE = vec3f(4.2, 14.5, 4.2);
const EDGE_SHADE = 0.66;
const EDGE_OPACITY = 0.75;

// How much of the pixel at `along` a diagonal and `across` it a bar covers.
fn covered(bar: vec3f, size: f32, along: f32, across: f32) -> f32 {
    let middle = 0.5 * (bar.x + bar.y) * size;
    let outside = max(abs(along - middle) - 0.5 * (bar.y - bar.x) * size, across - bar.z * size);
    return clamp(0.5 - outside, 0.0, 1.0);
}

@compute @workgroup_size(8, 8)
fn main(
    @builtin(global_invocation_id) gid: vec3u,
    @builtin(workgroup_id) tile: vec3u,
    @builtin(local_invocation_index) lane: u32,
) {
    if lane < 32u { atomicStore(&nearby[lane], 0u); }
    workgroupBarrier();
    let tile_center = vec2f(settings.origin) + vec2f(tile.xy * 8u) + 4.0;
    for (var k = lane; k < settings.count; k += 64u) {
        let p = settings.points[k];
        let reach = 5.0 + 0.7072 * (EDGE.y + EDGE.z) * p.w;
        if all(abs(p.xy - tile_center) <= vec2f(reach)) {
            atomicOr(&nearby[k / 32u], 1u << (k % 32u));
        }
    }
    workgroupBarrier();
    if any(gid.xy >= textureDimensions(dest)) { return; }
    let xy = vec2f(settings.origin) + vec2f(gid.xy) + 0.5;
    var color = fx_sample(source, settings.image, xy, false);
    for (var word = 0u; word < (settings.count + 31u) / 32u; word++) {
        for (var left = atomicLoad(&nearby[word]); left != 0u; left &= left - 1u) {
            let p = settings.points[32u * word + firstTrailingBit(left)];
            let d = abs(xy - p.xy);
            let along = 0.70710678 * (d.x + d.y);
            let across = 0.70710678 * abs(d.x - d.y);
            let edge = EDGE_OPACITY * covered(EDGE, p.w, along, across);
            if edge > 0.0 {
                let tint = unpack4x8unorm(bitcast<u32>(p.z)).zyx;
                color = mix(color, vec4f(tint * EDGE_SHADE, 1.0), edge);
                color = mix(color, vec4f(tint, 1.0), covered(BAR, p.w, along, across));
            }
        }
    }
    textureStore(dest, vec2i(gid.xy), fx_stored(color, settings.store));
}
