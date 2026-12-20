// Floating point sums (not averages): never give padded texels weight.
@group(0) @binding(0) var src: texture_2d<f32>;
@group(0) @binding(1) var dst: texture_storage_2d<rgba32float, write>;
@group(0) @binding(2) var<uniform> rect: vec4<f32>;

@compute @workgroup_size(8, 8)
fn cs_area(@builtin(global_invocation_id) id: vec3<u32>) {
    if any(id.xy >= textureDimensions(dst)) { return; }
    var sum = vec4<f32>(0.0);
    if rect.z > rect.x {
        let origin = vec2<i32>(floor(rect.xy)) + 4 * vec2<i32>(id.xy);
        for (var y = 0; y < 4; y++) {
            for (var x = 0; x < 4; x++) {
                let p = origin + vec2<i32>(x, y);
                let q = vec2<f32>(p);
                let w = min(q + 1.0, rect.zw) - max(q, rect.xy);
                if all(w > vec2<f32>(0.0)) {
                    sum += textureLoad(src, p, 0) * (w.x * w.y);
                }
            }
        }
    } else {
        let size = textureDimensions(src);
        for (var y = 0u; y < min(2u, size.y); y++) {
            for (var x = 0u; x < min(2u, size.x); x++) {
                sum += textureLoad(src, 2u * id.xy + vec2<u32>(x, y), 0);
            }
        }
    }
    textureStore(dst, id.xy, sum);
}
