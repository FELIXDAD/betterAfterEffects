// A cross of six faces, three wide and four high: which one `ray` meets, and where on it.
fn on_cross(ray: vec3f, size: vec2f) -> vec2f {
    let a = abs(ray);
    var face = vec2f(1.0, 1.0);
    var xy = vec2f(0.0);
    if a.x >= a.y && a.x >= a.z {
        face.x = select(0.0, 2.0, ray.x > 0.0);
        xy = vec2f(-sign(ray.x) * ray.z, ray.y) / a.x;
    } else if a.y >= a.z {
        face.y = select(0.0, 2.0, ray.y > 0.0);
        xy = vec2f(ray.x, -sign(ray.y) * ray.z) / a.y;
    } else if ray.z >= 0.0 {
        xy = ray.xy / a.z;
    } else {
        face.y = 3.0;
        xy = vec2f(ray.x, -ray.y) / a.z;
    }
    let one = size / vec2f(3.0, 4.0);
    return face * one + (0.5 + 0.5 * xy) * (one - 1.0);
}
// The environment's pixel in column `q.x` and row `q.y`.
fn pixel(q: vec2f) -> vec4f {
    let img = u.images[1];
    return fx_sample(map_a, img, img.origin + (q + 0.5) / img.scale, false);
}
// Filter Environment: how many pixels are left of row `j` of a spherical one, which is
// as much shorter on the sphere.
fn shorter(j: f32, size: vec2f) -> f32 {
    let up = ((j + 0.5) / (size.y - 1.0) - 0.5) * 3.14159265;
    return clamp(floor(size.x * cos(up) + 0.5), 1.0, size.x);
}
// The rows made so much shorter, each from the left: weights that fall in a smooth curve
// to nothing one of the new pixels away.
@compute @workgroup_size(8,8)
fn shorten(@builtin(global_invocation_id) id: vec3u) {
    let size = vec2f(u.images[1].size);
    let at = vec2f(id.xy);
    if any(at >= size) { return; }
    let n = shorter(at.y, size);
    var c = vec4f(0.0);
    if n == size.x {
        c = pixel(at);
    } else if at.x < n {
        let wide = size.x / n;
        let middle = (at.x + 0.5) * wide - 0.5;
        var sum = 0.0;
        for (var x = ceil(middle - wide); x < middle + wide; x += 1.0) {
            let w = 1.0 - smoothstep(0.0, wide, abs(x - middle));
            c += w * pixel(vec2f(x - size.x * floor(x / size.x), at.y));
            sum += w;
        }
        c /= sum;
    }
    textureStore(out_tex, vec2i(id.xy), c);
}
// The environment at `at`, between its pixels (counted from the middle of the first, as in
// AE). A spherical one goes on round the back.
fn surroundings(at: vec2f, round_: bool) -> vec4f {
    let size = vec2f(u.images[1].size);
    let low = floor(at);
    let part = at - low;
    var rows: array<vec4f, 2>;
    for (var i = 0u; i < 2u; i++) {
        let y = clamp(low.y + f32(i), 0.0, size.y - 1.0);
        var c: array<vec4f, 2>;
        for (var k = 0u; k < 2u; k++) {
            var x = low.x + f32(k);
            if round_ { x -= size.x * floor(x / size.x); }
            x = clamp(x, 0.0, size.x - 1.0);
            if has(1u) {
                // Its row as long again, between the pixels that are left.
                let n = shorter(y, size);
                let short = (x + 0.5) * n / size.x - 0.5;
                let left = i32(floor(short));
                let count = i32(n);
                c[k] = mix(textureLoad(map_b, vec2i((left + count) % count, i32(y)), 0),
                    textureLoad(map_b, vec2i((left + 1) % count, i32(y)), 0), fract(short));
            } else {
                c[k] = pixel(vec2f(x, y));
            }
        }
        rows[i] = mix(c[0], c[1], part.x);
    }
    return mix(rows[0], rows[1], part.y);
}
// Where in the environment, `size` pixels large, the pixel at `p` looks (AE 26.2.1).
fn looks_at(p: vec2f, size: vec2f) -> vec2f {
    let zoom = u.values[61].w * u.scale;
    let q = (p - 0.5 - 0.5 * vec2f(u.layer.xy + u.layer.zw)) / zoom;
    // Lens Distortion: so much farther, or less far, from where the camera looks.
    let away = length(q);
    let angle = atan(away) * (1.0 + value(5u) * 0.01);
    let aside = q / max(away, 1e-9) * sin(angle);
    let d = u.values[61].xyz * aside.x + u.values[62].xyz * aside.y + u.values[63].xyz * cos(angle);
    // Horizontal Pan: per cent of all the way round.
    let pan = value(2u) * 0.01 * 6.2831853;
    let ray = vec3f(cos(pan) * d.x + sin(pan) * d.z, d.y, -sin(pan) * d.x + cos(pan) * d.z);
    if value(4u) == 3.0 { return on_cross(ray, size); }
    if value(4u) == 2.0 {
        let out = ray.xy / max(0.00001, length(ray.xy)) * acos(clamp(ray.z, -1.0, 1.0));
        return (0.5 + out / 6.2831853) * (size - 1.0);
    }
    let up = asin(clamp(ray.y, -1.0, 1.0)) / 3.14159265;
    return vec2f(fract(0.5 + atan2(ray.x, ray.z) / 6.2831853), 0.5 + up) * size;
}
fn evaluate(p: vec2f) -> vec4f {
    // Without a camera there is nothing.
    if !has(0u) || u.values[61].w <= 0.0 { return vec4f(0.0); }
    return surroundings(looks_at(p, vec2f(u.images[1].size)), value(4u) == 1.0);
}
