// Floating point sums (not averages): never give padded texels weight.
@group(0) @binding(0) var src: texture_2d<f32>;
@group(0) @binding(1) var dst: texture_storage_2d<rgba32float, write>;
struct Source {
    rect: vec4<f32>,
    // Of a picture as it is kept (composite.wgsl `texel`): the pixel of it that is
    // its first texel.
    at: vec2<i32>,
    // 1: it is one.
    kept: u32,
    // 1: its colour is not multiplied with alpha yet.
    straight: u32,
}
@group(0) @binding(2) var<uniform> params: Source;

fn texel(p: vec2<i32>) -> vec4<f32> {
    let straight = params.straight != 0u;
    if params.kept == 0u {
        let own = textureLoad(src, p, 0);
        return select(own, vec4<f32>(own.rgb * own.a, own.a), straight);
    }
    let q = p - params.at;
    if any(q < vec2<i32>(0)) || any(q >= vec2<i32>(textureDimensions(src))) {
        return vec4<f32>(0.0);
    }
    let c = textureLoad(src, q, 0);
    let v = select(c, vec4<f32>(c.rgb * c.a, c.a), straight);
    let cut = bitcast<vec4<f32>>(bitcast<vec4<u32>>(v) & vec4<u32>(0xffffe000u));
    let small = trunc(v * 16777216.0) / 16777216.0;
    return select(cut, small, abs(v) < vec4<f32>(0.00006103515625));
}

@compute @workgroup_size(8, 8)
fn cs_area(@builtin(global_invocation_id) id: vec3<u32>) {
    if any(id.xy >= textureDimensions(dst)) { return; }
    let rect = params.rect;
    var sum = vec4<f32>(0.0);
    if rect.z > rect.x {
        let origin = vec2<i32>(floor(rect.xy)) + 4 * vec2<i32>(id.xy);
        for (var y = 0; y < 4; y++) {
            for (var x = 0; x < 4; x++) {
                let p = origin + vec2<i32>(x, y);
                let q = vec2<f32>(p);
                let w = min(q + 1.0, rect.zw) - max(q, rect.xy);
                if all(w > vec2<f32>(0.0)) {
                    sum += texel(p) * (w.x * w.y);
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
