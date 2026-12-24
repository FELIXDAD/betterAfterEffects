// Bilateral Blur as in AE 26.2.1: in CIELAB, where the lightness decides which pixels count to
// each other (Colorize off: in shades of grey). The pictures between hold colours times alpha.
const TO_XYZ = mat3x3f(vec3f(0.4124564, 0.2126729, 0.0193339) / vec3f(0.95047, 1., 1.08883),
    vec3f(0.3575761, 0.7151522, 0.1191920) / vec3f(0.95047, 1., 1.08883),
    vec3f(0.1804375, 0.0721750, 0.9503041) / vec3f(0.95047, 1., 1.08883));
const FROM_XYZ = mat3x3f(vec3f(3.2404542, -0.9692660, 0.0556434) * 0.95047,
    vec3f(-1.5371385, 1.8760108, -0.2040259), vec3f(-0.4985314, 0.0415560, 1.0572252) * 1.08883);
fn lab(rgb: vec3f) -> vec3f {
    let c = max(rgb, vec3f(0.));
    let light = select(pow((c + 0.055) / 1.055, vec3f(2.4)), c / 12.92, c <= vec3f(0.04045));
    let t = TO_XYZ * light;
    let f = select(pow(t, vec3f(1. / 3.)), t * 7.787037 + 4. / 29., t <= vec3f(216. / 24389.));
    return vec3f(1.16 * f.y - 0.16, 5. * (f.x - f.y), 2. * (f.y - f.z));
}
fn from_lab(c: vec3f) -> vec3f {
    let y = (c.x + 0.16) / 1.16;
    let f = vec3f(y + 0.2 * c.y, y, y - 0.5 * c.z);
    let t = select(f * f * f, (f - 4. / 29.) / 7.787037, f <= vec3f(6. / 29.));
    let light = max(FROM_XYZ * t, vec3f(0.));
    return select(1.055 * pow(light, vec3f(1. / 2.4)) - 0.055, light * 12.92, light <= vec3f(0.0031308));
}
fn lightness(c: vec4f) -> f32 { return c.x / max(c.w, 1e-6); }
// Twice the square of how far apart two lightnesses may be.
fn spread() -> f32 {
    let deviation = 1.118 * (0.0525 + 0.00415 * value(2));
    return 2. * deviation * deviation;
}
// How far apart two pixels may be, in pixels of the picture at hand.
fn reach() -> f32 { return max(0.4748 * value(1) * u.scale, 0.05); }

fn line(p: vec2f) -> vec4f {
    let step = select(vec2f(1., 0.), vec2f(0., 1.), u.index == 1u);
    let own = aux(p);
    let here = lightness(own);
    let far = 0.5 / (reach() * reach());
    let near = 1. / spread();
    let taps = clamp(i32(ceil(2.6 * reach())), 1, 32);
    var sum = fx_bilinear(input_tex, u.images[0], p, false);
    for (var i = 1; i <= taps; i++) {
        let away = f32(i * i) * far;
        for (var side = -1; side <= 1; side += 2) {
            let q = p + f32(i * side) * step;
            let guide = aux(q);
            if guide.w <= 0. { continue; }
            let d = lightness(guide) - here;
            sum += exp(-away - d * d * near) * fx_bilinear(input_tex, u.images[0], q, false);
        }
    }
    // (Nothing there: nothing to blur.)
    if own.w <= 0. { return vec4f(0.); }
    return sum * (own.w / max(sum.w, 1e-6));
}
// What decides: the picture before the first line.
fn aux(p: vec2f) -> vec4f { return fx_bilinear(map_a, u.images[1], p, false); }

// From a smaller picture: of the four pixels around, those like the one here.
fn enlarged(p: vec2f, own: vec3f) -> vec4f {
    let image = u.images[2];
    let at = (p - image.origin) * image.scale - 0.5;
    let base = vec2i(floor(at));
    let f = fract(at);
    let near = 1. / spread();
    var sum = vec4f(0.);
    for (var y = 0; y < 2; y++) { for (var x = 0; x < 2; x++) {
        let q = base + vec2i(x, y);
        let guide = fx_load(map_a, u.images[1], q, false);
        if guide.w <= 0. { continue; }
        let d = lightness(guide) - own.x;
        let w = select(1. - f.x, f.x, x == 1) * select(1. - f.y, f.y, y == 1);
        sum += (w + 1e-4) * exp(-d * d * near) * fx_load(map_b, image, q, false);
    }}
    return sum;
}

fn evaluate(p: vec2f) -> vec4f {
    if u.stage == 1u { return line(p); }
    let c = src(p);
    // (By the grey it gives.)
    let grey = dot(c.rgb, vec3f(0.3857, 0.4979, 0.1105)) / 0.9941;
    let own = select(vec3f(grey, 0., 0.), lab(c.rgb), enabled(3));
    if u.stage == 0u { return vec4f(own * c.a, c.a); }
    var sum = vec4f(0.);
    if u.index == 0u { sum = fx_bilinear(map_b, u.images[2], p, false); } else { sum = enlarged(p, own); }
    let blurred = select(own, sum.xyz / max(sum.w, 1e-9), sum.w > 1e-9);
    if enabled(3) { return output(from_lab(blurred), c.a); }
    return output(blurred.xxx, c.a);
}
