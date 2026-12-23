// Temporal Smoothing of Auto Levels, Auto Contrast, Auto Color and the automatic
// amounts of Shadow/Highlight, as AE 26.2.1 does it: on each side of the current frame, from the far end of the
// window towards it, v = s v + (1 - s) v(next), where s is how much the
// histograms of the two frames have in common, in each channel; then the mean
// of both sides. Here from the current frame outwards, which is the same: of
// every frame counts what the nearer ones left (`left`).
struct Settings {
    // The texels of a frame's mapping, and where its histogram starts.
    width: u32,
    histogram: u32,
    // `follow_levels`: 1 if `first` has what the nearer frames came to.
    // `join_levels`: 1 for the side before, 2 for the one after.
    so_far: u32,
    // What the difference of two histograms counts.
    apart: f32,
}
@group(0) @binding(0) var<uniform> u: Settings;
@group(0) @binding(1) var dst: texture_storage_2d<WORKING_FORMAT, write>;
@group(0) @binding(2) var first: texture_2d<f32>;
@group(0) @binding(3) var second: texture_2d<f32>;
@group(0) @binding(4) var third: texture_2d<f32>;
@group(0) @binding(5) var fourth: texture_2d<f32>;

// `first`: the nearer frames; `second`: the mapping of the last of them;
// `third`, `fourth`: the histograms of that one and of the next further out.
@compute @workgroup_size(8, 8)
fn follow_levels(@builtin(global_invocation_id) id: vec3u) {
    if id.x > u.width || id.y != 0u { return; }
    var apart = vec3f(0.0);
    for (var k = 0u; k < 256u; k++) {
        let at = vec2u(u.histogram + k, 0u);
        apart += abs(textureLoad(third, at, 0).rgb - textureLoad(fourth, at, 0).rgb);
    }
    let alike = max(1.0 - u.apart * apart, vec3f(0.0));
    var left = vec3f(1.0);
    var sum = vec3f(0.0);
    if u.so_far != 0u {
        left = textureLoad(first, vec2u(u.width, 0u), 0).rgb;
        sum = textureLoad(first, id.xy, 0).rgb;
    }
    if id.x == u.width {
        textureStore(dst, id.xy, vec4f(left * alike, 1.0));
    } else {
        let v = textureLoad(second, id.xy, 0).rgb;
        textureStore(dst, id.xy, vec4f(sum + left * (1.0 - alike) * v, 1.0));
    }
}

fn side(so_far: texture_2d<f32>, last: texture_2d<f32>, x: u32, has: bool) -> vec3f {
    let v = textureLoad(last, vec2u(x, 0u), 0).rgb;
    if !has { return v; }
    let left = textureLoad(so_far, vec2u(u.width, 0u), 0).rgb;
    return textureLoad(so_far, vec2u(x, 0u), 0).rgb + left * v;
}

// `first`, `second`: what came of the side before and the mapping of its last
// frame; `third`, `fourth`: the same of the side after.
@compute @workgroup_size(8, 8)
fn join_levels(@builtin(global_invocation_id) id: vec3u) {
    if id.x >= u.width || id.y != 0u { return; }
    let before = side(first, second, id.x, (u.so_far & 1u) != 0u);
    let after = side(third, fourth, id.x, (u.so_far & 2u) != 0u);
    textureStore(dst, id.xy, vec4f(0.5 * (before + after), 1.0));
}
