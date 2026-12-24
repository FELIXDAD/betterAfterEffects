// The picture drawn four times or twice, each time moved by a part of a pixel, as one.
struct Join {
    // The first row of this part, and how large the picture is.
    first: i32,
    width: i32,
    height: i32,
    times: i32,
}
@group(0) @binding(0) var<uniform> u: Join;
@group(0) @binding(1) var a: texture_2d<f32>;
@group(0) @binding(2) var b: texture_2d<f32>;
@group(0) @binding(3) var c: texture_2d<f32>;
@group(0) @binding(4) var d: texture_2d<f32>;
@group(0) @binding(5) var out: texture_storage_2d<rgba16float, write>;

@compute @workgroup_size(8, 8)
fn join(@builtin(global_invocation_id) id: vec3u) {
    let q = vec2i(id.xy);
    let to = q + vec2i(0, u.first);
    if to.x >= u.width || to.y >= u.height { return; }
    var sum = textureLoad(a, q, 0) + textureLoad(b, q, 0);
    if u.times == 4 { sum += textureLoad(c, q, 0) + textureLoad(d, q, 0); }
    textureStore(out, to, sum / f32(u.times));
}
