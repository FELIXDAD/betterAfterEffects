// Every stroke of a Paint effect in one pass: a pixel goes through the dabs of
// its tile in drawing order, builds each stroke's paint up, then lays it on
// what is there (AE 26.2.1, measured).

struct Params {
    input: FxImage,
    // The layer before any paint (the Eraser's Paint Only).
    original: FxImage,
    // The Clone Stamp's source.
    source: FxImage,
    roi: vec4i,
    columns: u32,
    store: u32,
    pad: vec2u,
}

struct Stroke {
    // Straight color and the stroke's opacity.
    color: vec4f,
    // Brush, clone, eraser of the layer, of the paint, of the last stroke.
    kind: u32,
    // A number of `generated_blend`, or SILHOUETTE_LUMA.
    mode: u32,
    // 0 RGBA, 1 RGB, 2 Alpha.
    channels: u32,
    pad0: u32,
    // Where the Clone Stamp reads: a pixel's place in the source.
    clone_matrix: vec4f,
    clone_origin: vec2f,
    pad: vec2f,
}

struct Dab {
    center: vec2f,
    stroke: u32,
    pad0: u32,
    // Pixels to the round brush the dab is of.
    to_brush: vec4f,
    flow: f32,
    opacity: f32,
    // Where the edge is half gone, and how wide it is before AE's stamp blurs
    // it, both in brush lengths; the blur and the edge's shift, in pixels.
    middle: f32,
    width: f32,
    blur: f32,
    shift: f32,
    pad: vec2f,
}

const CLONE: u32 = 1u;
const ERASE_LAYER: u32 = 2u;
const ERASE_PAINT: u32 = 3u;
const ERASE_LAST: u32 = 4u;
const SILHOUETTE_LUMA: u32 = 100u;

@group(0) @binding(0) var<uniform> u: Params;
@group(0) @binding(1) var src: texture_2d<f32>;
@group(0) @binding(2) var dst: texture_storage_2d<WORKING_FORMAT, write>;
@group(0) @binding(3) var<storage, read> dabs: array<Dab>;
@group(0) @binding(4) var<storage, read> bins: array<u32>;
@group(0) @binding(5) var<storage, read> strokes: array<Stroke>;
@group(0) @binding(6) var original_src: texture_2d<f32>;
@group(0) @binding(7) var clone_src: texture_2d<f32>;

// Where exp(-6.25 t²) is a half.
const HALF: f32 = 0.333;

fn dab_strength(dab: Dab, point: vec2f) -> f32 {
    let m = mat2x2f(dab.to_brush.xy, dab.to_brush.zw);
    let q = m * (point - dab.center);
    let d = length(q);
    // Brush lengths per pixel across the edge (a flat brush's are apart).
    let across = select(1.0, length(q * m) / max(d, 1e-6), d > 1e-6);
    let width = length(vec2f(dab.width, dab.blur * across));
    let t = max(d - dab.middle - dab.shift * across + HALF * width, 0.0) / width;
    return select(exp(-6.25 * t * t), 0.0, t >= 1.0);
}

fn lay(under: vec4f, color: vec3f, alpha: f32, mode: u32, channels: u32, point: vec2f) -> vec4f {
    if alpha <= 0.0 { return under; }
    if mode == SILHOUETTE_LUMA {
        return under * (1.0 - alpha * lum(color));
    }
    if channels == 0u { return generated_blend(under, color, alpha, mode); }
    var base = fx_unpremult(under).rgb;
    if channels == 1u {
        let over = generated_blend(vec4f(base, 1.0), color, alpha, mode).rgb;
        return vec4f(over * under.a, under.a);
    }
    // Alpha: how bright the paint is becomes how opaque the layer is. What
    // paint made transparent before has the layer's own color.
    if under.a <= 0.0 {
        base = fx_unpremult(fx_sample(original_src, u.original, point, false)).rgb;
    }
    let matte = generated_blend(vec4f(vec3f(under.a), 1.0), vec3f(lum(color)), alpha, mode).r;
    let a = saturate(matte);
    return vec4f(base * a, a);
}

@compute @workgroup_size(8, 8)
fn main(@builtin(global_invocation_id) id: vec3u) {
    if any(id.xy >= vec2u(u.roi.zw - u.roi.xy)) { return; }
    let point = vec2f(u.roi.xy + vec2i(id.xy)) + 0.5;
    let tile = id.xy / 32u;
    let bin = (tile.y * u.columns + tile.x) * 2u;
    let first = bins[bin];
    let count = bins[bin + 1u];
    var image = fx_sample(src, u.input, point, false);
    var before_last = image;
    var i = 0u;
    while i < count {
        let current = dabs[bins[first + i]].stroke;
        let stroke = strokes[current];
        // Each dab brings the paint towards its opacity.
        var paint = 0.0;
        while i < count {
            let dab = dabs[bins[first + i]];
            if dab.stroke != current { break; }
            paint = mix(paint, dab.opacity, dab.flow * dab_strength(dab, point));
            i++;
        }
        if paint <= 0.0 { continue; }
        paint *= stroke.color.a;
        let under = image;
        switch stroke.kind {
            case ERASE_LAYER: { image = under * (1.0 - paint); }
            case ERASE_PAINT: {
                image = mix(under, fx_sample(original_src, u.original, point, false), paint);
            }
            case ERASE_LAST: { image = mix(under, before_last, paint); }
            case CLONE: {
                let m = mat2x2f(stroke.clone_matrix.xy, stroke.clone_matrix.zw);
                let place = m * point + stroke.clone_origin;
                let source = fx_bilinear(clone_src, u.source, place, false);
                image = lay(under, fx_unpremult(source).rgb, source.a * paint, stroke.mode,
                            stroke.channels, point);
                before_last = under;
            }
            default: {
                image = lay(under, stroke.color.rgb, paint, stroke.mode, stroke.channels, point);
                before_last = under;
            }
        }
        if u.store != 1u { image = clamp(image, vec4f(0.0), vec4f(1.0)); }
    }
    textureStore(dst, vec2i(id.xy), fx_stored(image, u.store));
}
