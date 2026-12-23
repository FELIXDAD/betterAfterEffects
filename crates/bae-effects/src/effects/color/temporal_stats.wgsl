struct Settings {
    width: u32,
    has_gate: u32,
    weight: f32,
    // Whether `previous` has its count after the statistics.
    counted: u32,
    // Texels of the images compared: their textures can be larger, and what is
    // in the rest of them is of no image.
    previous_size: vec2f,
    next_size: vec2f,
    // The statistics are levels, and a frame counts the less the more its own
    // are off the current frame's (`own`).
    by_likeness: u32,
}
@group(0) @binding(0) var<uniform> u: Settings;
@group(0) @binding(1) var dst: texture_storage_2d<WORKING_FORMAT, write>;
@group(0) @binding(2) var previous: texture_2d<f32>;
@group(0) @binding(3) var next: texture_2d<f32>;
@group(0) @binding(4) var gate: texture_2d<f32>;
@group(0) @binding(5) var own: texture_2d<f32>;

var<workgroup> differences: array<f32, 64>;

@compute @workgroup_size(8, 8)
fn scene_compare(@builtin(local_invocation_index) lane: u32) {
    var diff = 0.0;
    // Compare a regular 16 × 16 grid, in normalized layer coordinates.
    for (var i = lane; i < 256u; i += 64u) {
        let uv = (vec2f(f32(i % 16u), f32(i / 16u)) + 0.5) / 16.0;
        let a = textureLoad(previous, vec2i(uv * u.previous_size), 0);
        let b = textureLoad(next, vec2i(uv * u.next_size), 0);
        let d = abs(a - b);
        diff += max(max(d.r, d.g), max(d.b, d.a));
    }
    differences[lane] = diff;
    workgroupBarrier();
    if lane == 0u {
        var total = 0.0;
        for (var i = 0u; i < 64u; i++) { total += differences[i]; }
        let intact = u.has_gate == 0u || textureLoad(gate, vec2i(0), 0).r > 0.0;
        let same_scene = intact && total / 256.0 < 0.22;
        textureStore(dst, vec2i(0), vec4f(f32(same_scene), 0.0, 0.0, 1.0));
    }
}

// The levels that become black and white, 0-255, of the two endpoints or of a
// table of 256 levels.
struct Ends { black: vec3f, white: vec3f }
fn ends_of(t: texture_2d<f32>) -> Ends {
    if u.width == 2u {
        return Ends(255.0 * textureLoad(t, vec2i(0), 0).rgb, 255.0 * textureLoad(t, vec2i(1, 0), 0).rgb);
    }
    var ends = Ends(vec3f(-1.0), vec3f(256.0));
    for (var k = 0; k < 256; k++) {
        let v = textureLoad(t, vec2i(k, 0), 0).rgb;
        ends.black += select(vec3f(0.0), vec3f(1.0), v <= vec3f(0.0));
        ends.white -= select(vec3f(0.0), vec3f(1.0), v >= vec3f(1.0));
    }
    return Ends(max(ends.black, vec3f(0.0)), min(ends.white, vec3f(255.0)));
}

// How much a frame counts whose levels are `off` from the current ones on
// average (AE 26.2.1, frames of a gray ramp of other lengths).
fn likeness(off: f32) -> f32 {
    var at = array<vec2f, 12>(vec2f(0.0, 1.0), vec2f(4.0, 0.97), vec2f(8.0, 0.75), vec2f(12.0, 0.66),
        vec2f(16.0, 0.62), vec2f(20.0, 0.51), vec2f(24.0, 0.42), vec2f(28.0, 0.36), vec2f(32.0, 0.31),
        vec2f(40.0, 0.23), vec2f(46.0, 0.16), vec2f(60.0, 0.0));
    for (var i = 1; i < 12; i++) {
        if off < at[i].x {
            return mix(at[i - 1].y, at[i].y, (off - at[i - 1].x) / (at[i].x - at[i - 1].x));
        }
    }
    return 0.0;
}

@compute @workgroup_size(8, 8)
fn mix_temporal_stats(@builtin(global_invocation_id) id: vec3u) {
    if id.x > u.width || id.y != 0u { return; }
    let allowed = u.has_gate == 0u || textureLoad(gate, vec2i(0), 0).r > 0.0;
    var weight = select(0.0, u.weight, allowed);
    if u.by_likeness != 0u && allowed {
        let now = ends_of(own);
        let then = ends_of(next);
        let off = abs(then.black - now.black) + abs(then.white - now.white);
        weight *= likeness(dot(off, vec3f(1.0)) / 6.0);
    }
    var count = 1.0;
    if u.counted != 0u {
        count = textureLoad(previous, vec2i(i32(u.width), 0), 0).r;
    }
    if id.x == u.width {
        textureStore(dst, id.xy, vec4f(count + weight, 0.0, 0.0, 1.0));
    } else {
        let a = textureLoad(previous, id.xy, 0);
        let b = textureLoad(next, id.xy, 0);
        textureStore(dst, id.xy, mix(a, b, weight / (count + weight)));
    }
}
