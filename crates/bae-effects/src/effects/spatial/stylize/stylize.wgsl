const LUMA = vec3<f32>(0.299, 0.587, 0.114);

fn clamp_to_rect(p: vec2<f32>, rect: vec4<i32>) -> vec2<f32> {
    return clamp(p, vec2<f32>(rect.xy), vec2<f32>(rect.zw - 1));
}

@compute @workgroup_size(8, 8)
fn emboss(@builtin(global_invocation_id) id: vec3<u32>) {
    let p = f.out.xy + vec2<i32>(id.xy);
    if any(p >= f.out.zw) { return; }
    let c = load(src, f.src, p);
    let xy = vec2<f32>(p);
    let delta = f.arg[0].xy;
    let front = bilinear(src, f.src, clamp_to_rect(xy + delta, f.src));
    let back = bilinear(src, f.src, clamp_to_rect(xy - delta, f.src));
    let base = straight(c);
    let relief = (front.rgb - back.rgb) * f.arg[0].z;
    let tone = select(vec3<f32>(128.0 / 255.0), base, f.arg[1].x != 0.0);
    let colored = saturate(tone + relief);
    store(p, vec4<f32>(mix(colored, base, f.arg[0].w) * c.a, c.a));
}

// Cartoon (AE 26.2.1, read as floats). It works on coded colours, each channel to
// the power 0.625, black where the layer is empty and past its edges. The passes
// hand on light and two colour differences: AE measures how far apart two pixels
// are by them, and their mean is that of the colours.
fn cartoon_split(c: vec3<f32>) -> vec3<f32> {
    let light = dot(c, LUMA);
    return vec3<f32>(light, (c.b - light) * (0.5 / 0.886), (c.r - light) * (0.5 / 0.701));
}

fn cartoon_join(v: vec3<f32>) -> vec3<f32> {
    let r = v.x + v.z * (0.701 / 0.5);
    let b = v.x + v.y * (0.886 / 0.5);
    return max(vec3<f32>(r, (v.x - LUMA.r * r - LUMA.b * b) / LUMA.g, b), vec3<f32>(0.0));
}

@compute @workgroup_size(8, 8)
fn cartoon_code(@builtin(global_invocation_id) id: vec3<u32>) {
    let p = f.out.xy + vec2<i32>(id.xy);
    if any(p >= f.out.zw) { return; }
    let c = load(src, f.src, p);
    store(p, vec4<f32>(cartoon_split(pow(max(straight(c), vec3<f32>(0.0)), vec3<f32>(0.625))), c.a));
}

// What pixels `i` away count for that are so far apart, squared. AE reads that from
// a table of 101, down to 0.01.
fn cartoon_weight(apart: vec2<f32>, i: i32) -> vec2<f32> {
    let entry = floor(apart * f.arg[1].x);
    let away = f32(i * i) * f.arg[0].w;
    return select(vec2<f32>(0.0), exp2(entry * f.arg[1].y - away), entry <= vec2<f32>(100.0));
}

// Detail Radius and Threshold: one line of a bilateral blur, along the rows and the
// columns, twice for the strokes and three times for the shades.
@compute @workgroup_size(8, 8)
fn cartoon_smooth(@builtin(global_invocation_id) id: vec3<u32>) {
    let p = f.out.xy + vec2<i32>(id.xy);
    if any(p >= f.out.zw) { return; }
    let here = load(src, f.src, p);
    let axis = vec2<i32>(f.arg[0].xy);
    let radius = i32(f.arg[0].z);
    // So many pixels of the line are there on either side.
    let sides = vec2<i32>(dot(p - f.src.xy, axis), dot(f.src.zw - 1 - p, axis));
    let both = min(radius, min(sides.x, sides.y));
    let place = p - f.src.xy;
    // As differences from here, which adds nothing itself but its weight.
    var sum = vec4<f32>(0.0);
    var norm = 1.0;
    for (var i = 1; i <= both; i++) {
        let a = textureLoad(src, place - axis * i, 0) - here;
        let b = textureLoad(src, place + axis * i, 0) - here;
        let weight = cartoon_weight(vec2<f32>(dot(a, a), dot(b, b)), i);
        sum += weight.x * a + weight.y * b;
        norm += weight.x + weight.y;
    }
    let onward = select(-axis, axis, sides.y > sides.x);
    for (var i = both + 1; i <= min(radius, max(sides.x, sides.y)); i++) {
        let d = textureLoad(src, place + onward * i, 0) - here;
        let weight = cartoon_weight(vec2<f32>(dot(d, d)), i).x;
        sum += weight * d;
        norm += weight;
    }
    store(p, here + sum / norm);
}

fn cartoon_light(p: vec2<i32>) -> f32 {
    return load(src, f.src, p).x;
}

// The strokes come of the difference of two blurs, five times over: along the
// rows first, each blur as a half float and what that leaves of it.
@compute @workgroup_size(8, 8)
fn cartoon_rows(@builtin(global_invocation_id) id: vec3<u32>) {
    let p = f.out.xy + vec2<i32>(id.xy);
    if any(p >= f.out.zw) { return; }
    let radius = i32(f.arg[0].x);
    var sum = vec2<f32>(cartoon_light(p));
    var norm = vec2<f32>(1.0);
    for (var i = 1; i <= radius; i++) {
        let weight = exp(-f32(i * i) * f.arg[0].yz);
        sum += weight * (cartoon_light(p - vec2<i32>(i, 0)) + cartoon_light(p + vec2<i32>(i, 0)));
        norm += 2.0 * weight;
    }
    let blurs = sum / norm;
    let halves = unpack2x16float(pack2x16float(blurs));
    store(p, vec4<f32>(halves, blurs - halves));
}

fn cartoon_row(p: vec2<i32>) -> vec2<f32> {
    let v = load(aux, f.aux, p);
    return v.xy + v.zw;
}

// A shade `t` of the way from one step to the next, `width` of it a slope: a
// smoothstep, and past a whole step the middle of a wider one.
fn cartoon_step(t: f32, width: f32) -> f32 {
    let z = (t - 0.5) / width;
    if width < 1.0 { return smoothstep(0.0, 1.0, 0.5 + z); }
    return 0.5 + z * width * (1.5 - 2.0 * z * z) / (1.5 - 0.5 / (width * width));
}

// The shades of `src` and the strokes of `aux` (`cartoon_rows`), still coded
// unless nothing comes after it.
@compute @workgroup_size(8, 8)
fn cartoon_shade(@builtin(global_invocation_id) id: vec3<u32>) {
    let p = f.out.xy + vec2<i32>(id.xy);
    if any(p >= f.out.zw) { return; }
    let c = load(src, f.src, p);
    var rgb = vec3<f32>(1.0);
    if f.arg[2].x > 0.0 {
        rgb = cartoon_join(c.xyz);
        let light = c.x;
        if light > 0.0 {
            var near: array<f32, 9>;
            for (var i = 0; i < 9; i++) { near[i] = cartoon_light(p + vec2<i32>(i % 3 - 1, i / 3 - 1)); }
            let across = near[2] + 2.0 * near[5] + near[8] - near[0] - 2.0 * near[3] - near[6];
            let down = near[6] + 2.0 * near[7] + near[8] - near[0] - 2.0 * near[1] - near[2];
            // Shading Smoothness, less of it where the light changes.
            let width = f.arg[2].y / max(1.0, 125.0 * length(vec2<f32>(across, down)));
            let at = light * f.arg[2].x;
            rgb *= (floor(at) + cartoon_step(fract(at), width)) / at;
        }
    }
    if f.arg[1].w > 0.0 {
        let radius = i32(f.arg[0].x);
        var sum = cartoon_row(p);
        var norm = vec2<f32>(1.0);
        for (var i = 1; i <= radius; i++) {
            let weight = exp(-f32(i * i) * f.arg[0].yz);
            sum += weight * (cartoon_row(p - vec2<i32>(0, i)) + cartoon_row(p + vec2<i32>(0, i)));
            norm += 2.0 * weight;
        }
        let blurs = sum / norm;
        let edge = max(0.0, f.arg[1].x * blurs.y - 5.0 * blurs.x + f.arg[1].y);
        rgb *= 1.0 - f.arg[1].w * (2.0 / 3.14159265) * atan(f.arg[1].z * edge);
    }
    if f.arg[2].z == 0.0 { store(p, vec4<f32>(cartoon_split(rgb), c.a)); return; }
    store(p, vec4<f32>(pow(rgb, vec3<f32>(1.6)) * c.a, c.a));
}

// Edge Enhancement moves the picture along its slope, the mean one of the square
// that ends 3.5 pixels from here: the light along its sides, upright and level.
@compute @workgroup_size(8, 8)
fn cartoon_sides(@builtin(global_invocation_id) id: vec3<u32>) {
    let p = f.out.xy + vec2<i32>(id.xy);
    if any(p >= f.out.zw) { return; }
    var sum = vec2<f32>(cartoon_light(p)) * f.arg[1].x;
    for (var i = 1; i <= 4; i++) {
        let level = vec2<i32>(i, 0);
        let upright = vec2<i32>(0, i);
        sum += f.arg[0][i - 1] * vec2<f32>(
            cartoon_light(p - upright) + cartoon_light(p + upright),
            cartoon_light(p - level) + cartoon_light(p + level),
        );
    }
    store(p, vec4<f32>(sum, 0.0, 1.0));
}

// The side of the square `far` from p, `t` of the way to the next pixel out.
fn cartoon_side(p: vec2<i32>, far: vec2<i32>, out: vec2<i32>, t: f32) -> vec2<f32> {
    return mix(load(aux, f.aux, p + far).xy, load(aux, f.aux, p + far + out).xy, t);
}

@compute @workgroup_size(8, 8)
fn cartoon_finish(@builtin(global_invocation_id) id: vec3<u32>) {
    let p = f.out.xy + vec2<i32>(id.xy);
    if any(p >= f.out.zw) { return; }
    let far = i32(f.arg[0].y);
    let t = f.arg[0].z;
    let x = vec2<i32>(1, 0);
    let y = vec2<i32>(0, 1);
    let slope = vec2<f32>(
        cartoon_side(p, x * far, x, t).x - cartoon_side(p, -x * far, -x, t).x,
        cartoon_side(p, y * far, y, t).y - cartoon_side(p, -y * far, -y, t).y,
    );
    let moved = vec2<f32>(p) + clamp(f.arg[0].x * slope, vec2<f32>(-f.arg[0].w), vec2<f32>(f.arg[0].w));
    let at = clamp_to_rect(moved, f.src);
    let q = vec2<i32>(at);
    let part = fract(at);
    var sum = vec4<f32>(0.0);
    for (var i = 0; i < 4; i++) {
        let o = vec2<i32>(i & 1, i >> 1);
        let c = load(src, f.src, min(q + o, f.src.zw - 1));
        let weight = select(1.0 - part, part, o == vec2<i32>(1));
        sum += weight.x * weight.y * vec4<f32>(cartoon_join(c.xyz) * c.a, c.a);
    }
    store(p, vec4<f32>(pow(sum.rgb / max(sum.a, 1e-6), vec3<f32>(1.6)) * sum.a, sum.a));
}

// Roughen Edges (AE 26.2.1, measured on 32-bpc ramps, steps and even alphas).
// The noise is Fractal Noise's Spline: each octave 1.75 times as fine as the
// one before and 0.757 times as strong. About 0, not normalised.
fn rough_fractal(p: vec2<f32>) -> f32 {
    let e = Evolution(u32(f.arg[2].w) * 747796405u, f.arg[2].y, i32(f.arg[2].z), 0u);
    let count = clamp(f.arg[2].x, 1.0, 10.0);
    var sum = 0.0;
    var amp = 1.0;
    var q = p;
    for (var i = 0; i < i32(ceil(count)); i++) {
        let uv = q - 0.5;
        let cell = vec2<i32>(floor(uv));
        let wx = bspline(fract(uv.x));
        let wy = bspline(fract(uv.y));
        var v = 0.0;
        for (var j = 0; j < 4; j++) {
            for (var k = 0; k < 4; k++) {
                v += wy[j] * wx[k] * lattice(cell + vec2<i32>(k - 1, j - 1), e);
            }
        }
        sum += amp * min(1.0, count - f32(i)) * SPLINE_CONTRAST * SPLINE_CONTRAST * (v - 0.5);
        q = q * 1.75 + vec2<f32>(19.13, 44.42);
        amp *= 0.757;
    }
    return sum;
}

// Its eight types take the same blurred alpha b apart. Without the noise each is the
// curve AE has, read as floats; how far the noise moves them is what gives AE's mean and
// spread at each distance from an edge.
@compute @workgroup_size(8, 8)
fn rough_output(@builtin(global_invocation_id) id: vec3<u32>) {
    let p = f.out.xy + vec2<i32>(id.xy);
    if any(p >= f.out.zw) { return; }
    let c = load(src, f.src, p);
    let blur = load(aux, f.aux, p);
    if blur.a == 0.0 {
        store(p, c);
        return;
    }
    let influence = f.arg[0].z;
    let mode = i32(f.arg[0].w);
    let q = (vec2<f32>(p) + 0.5 - f.arg[1].xy) / f.arg[1].zw;
    var rgb = straight(select(blur, c, c.a > 0.0));
    let b = min(blur.a, 1.0);
    // Roughen, Roughen Color and Spiky: the colours run into each other near an edge, as
    // the blur has them.
    if mode <= 2 || mode == 4 { rgb = mix(straight(blur), rgb, c.a * b); }
    let slope = 4.0 * b * (1.0 - b);
    var coverage = c.a;
    if mode <= 4 {
        // Roughen, Cut and Spiky: how far b, moved by the noise, is past the middle, times
        // b, or for Cut times the alpha. Steeper with Edge Sharpness times Scale: 11 at 1
        // and 100, Cut 9.
        let gain = select(f.arg[0].x, 3.0 + 0.6 * (f.arg[0].x - 1.0), mode == 3);
        let middle = 0.5 + gain * (b - 0.5);
        let reach = 0.6 * slope * influence;
        let times = select(b, c.a, mode == 3);
        // No octaves add up to more than this. Spikes reach out from where b is small.
        let far = select(reach, max(reach, 1.2 * influence), mode == 4) * 3.2;
        let enough = select(1.0, 2.0, mode == 2);
        var noise = 0.0;
        if influence > 0.0 && times * (middle - gain * far) < enough && middle + gain * far > 0.0 {
            noise = rough_fractal(q);
        }
        var moved = reach * noise;
        if mode == 4 { moved = influence * (0.04 + select(0.52 * slope, 1.16, noise > 0.0) * noise); }
        let whole = times * (middle + gain * moved);
        coverage = saturate(whole);
        // What is over full coverage takes the edge's colour away.
        if mode == 2 { rgb = mix(f.arg[3].rgb, rgb, saturate(whole - 1.0)); }
    } else {
        var noise = 0.0;
        if influence > 0.0 && slope > 0.0 { noise = rough_fractal(q); }
        if mode <= 6 {
            // Rusty: pits, deepest at the edge.
            let pit = saturate(influence * 11.0 * slope * (noise - 0.08));
            coverage *= 1.0 - pit;
            if mode == 6 { rgb = mix(rgb, f.arg[3].rgb, min(1.0, 2.0 * pit)); }
        } else {
            // Photocopy: ink at the edges, 10 of 255 of it left inside.
            let near = min(1.0, b + 0.35 * sqrt(slope) * influence * noise);
            let ink = saturate((10.0 / 255.0 + 1.0 + c.a - 2.0 * near) * (1.0 + 0.25 * f.arg[0].y));
            if mode == 7 { coverage *= ink; } else { rgb = mix(f.arg[3].rgb, rgb, ink); }
        }
    }
    store(p, vec4<f32>(rgb * coverage, coverage));
}

fn odd(n: f32) -> bool {
    return (i32(n) & 1) != 0;
}

@compute @workgroup_size(8, 8)
fn tile_resize(@builtin(global_invocation_id) id: vec3<u32>) {
    let p = f.out.xy + vec2<i32>(id.xy);
    if any(p >= f.out.zw) { return; }
    let x_axis = f.arg[0].w != 0.0;
    let origin = i32(f.arg[0].x);
    let footprint = f.arg[0].y / f.arg[0].z;
    let index = select(id.y, id.x, x_axis);
    let lo = f32(index) * footprint;
    let hi = min(f.arg[0].y, f32(index + 1u) * footprint);
    let start = max(origin + i32(floor(lo)), select(f.src.y, f.src.x, x_axis));
    let end = min(origin + i32(ceil(hi)), select(f.src.w, f.src.z, x_axis));
    var sum = vec4<f32>(0.0);
    for (var i = start; i < end; i++) {
        let q = select(vec2<i32>(p.x, i), vec2<i32>(i, p.y), x_axis);
        sum += overlap_1d(i - origin, lo, hi) * load(src, f.src, q);
    }
    store(p, sum / (hi - lo));
}

fn tile_texel(p: vec2<i32>, origin: vec2<i32>, size: vec2<i32>, mirror: bool) -> vec4<f32> {
    let q = select(((p % size) + size) % size, clamp(p, vec2<i32>(0), size - 1), mirror);
    let c = load(src, f.src, origin + q);
    if f.flags.x != 1u {
        return floor(saturate(c) * 255.0 + 0.5) / 255.0;
    }
    return c;
}

@compute @workgroup_size(8, 8)
fn motion_tile(@builtin(global_invocation_id) id: vec3<u32>) {
    let p = f.out.xy + vec2<i32>(id.xy);
    if any(p >= f.out.zw) { return; }
    let xy = vec2<f32>(p);
    let size = f.arg[1].zw;
    let tile = f.arg[0].zw;
    var t = (xy + 0.5 - f.arg[0].xy) / max(tile, vec2<f32>(1e-6)) + 0.5;
    t = select(t, vec2<f32>(0.5), tile == vec2<f32>(0.0));
    let phase = f.arg[2].x;
    if f.arg[2].z != 0.0 {
        if odd(floor(t.y)) { t.x -= phase; }
    } else {
        if odd(floor(t.x)) { t.y -= phase; }
    }
    let mirror = f.arg[2].y != 0.0;
    var uv = fract(t);
    if mirror {
        uv = select(uv, 1.0 - uv, vec2<bool>(odd(floor(t.x)), odd(floor(t.y))));
    }
    let origin = vec2<i32>(f.arg[1].xy);
    let point = uv * size - 0.5;
    let low = vec2<i32>(floor(point));
    let weight = fract(point);
    let dims = vec2<i32>(size);
    let a = tile_texel(low, origin, dims, mirror);
    let b = tile_texel(low + vec2<i32>(1, 0), origin, dims, mirror);
    let c = tile_texel(low + vec2<i32>(0, 1), origin, dims, mirror);
    let d = tile_texel(low + 1, origin, dims, mirror);
    let color = mix(mix(a, b, weight.x), mix(c, d, weight.x), weight.y);
    let coverage = saturate(min(xy + 1.0, f.arg[3].zw) - max(xy, f.arg[3].xy));
    store(p, color * coverage.x * coverage.y);
}

@compute @workgroup_size(8, 8)
fn radial_shadow_project(@builtin(global_invocation_id) id: vec3<u32>) {
    let p = f.out.xy + vec2<i32>(id.xy);
    if any(p >= f.out.zw) { return; }
    let light = f.arg[0].xy;
    let q = light + (vec2<f32>(p) - light) / f.arg[0].z;
    let c = bilinear(src, f.src, q);
    let shadow = f.arg[1];
    let influence = f.arg[2].x;
    let tint = saturate(2.1 * pow(influence, 0.74) * pow(saturate(1.0 - c.a), 0.78));
    let color = mix(shadow.rgb, straight(c), tint);
    let alpha = c.a * floor(f.arg[0].w * 255.0) / 255.0;
    store(p, vec4<f32>(saturate(color) * alpha, alpha));
}

@compute @workgroup_size(8, 8)
fn radial_shadow_over(@builtin(global_invocation_id) id: vec3<u32>) {
    let p = f.out.xy + vec2<i32>(id.xy);
    if any(p >= f.out.zw) { return; }
    let c = load(src, f.src, p);
    store(p, c + load(aux, f.aux, p) * (1.0 - c.a));
}
