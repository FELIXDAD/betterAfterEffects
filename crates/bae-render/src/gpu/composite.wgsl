// Layer compositing. One instance per layer op (a run of solids is one instanced
// draw). Buffers hold premultiplied RGBA of the working space's encoded values;
// AE's straight-colour blend formulas (docs/spec/ae/compositing-3d-color.md,
// AE-CMP-012/031/032/034) are evaluated on unpremultiplied values.
//
// Normal, Add (float) and Screen use fixed-function blending (the shader returns
// the premultiplied source). Every other case reads the backdrop from a copy of
// the target (`t_dst`; from the target itself on Apple's GPUs, `in_place` in
// gpu/mod.rs) and the pipeline replaces the pixel. With Blend Colors
// Using 1.0 Gamma every blend reads the backdrop: source and backdrop colour
// are raised to the gamma, blended, and the result raised to its inverse.
//
// 3D layers (FLAG_PROJECTIVE) use full homographies: the vertex stage emits
// homogeneous clip positions (w = camera depth, clipped at the near plane) and
// the fragment stage maps each pixel back into the layer with the inverse,
// measuring edge ramps with the local Jacobian. Pieces of layers split at 3D
// intersections carry clip half-planes in layer space. Motion-blurred layers
// (FLAG_MOTION) draw one quad over all placements and average the layer at
// every sample placement per pixel (AE-CMP-064). Lit 3D layers (FLAG_LIT) are
// shaded with AE's Classic 3D lighting from a record in `lighting`
// (light.rs: layout, CPU reference). Plain, lit and blurred draws use separate
// entry points so the plain path carries none of that code.

struct Draw {
    // input texel -> target texel: x' = a * x + b * y + c (a, b, c, ROI origin x), y' likewise.
    fwd_x: vec4<f32>,
    fwd_y: vec4<f32>,
    // target texel -> input texel.
    inv_x: vec4<f32>,
    inv_y: vec4<f32>,
    // Content rectangle in input texels (x0, y0, x1, y1).
    rect: vec4<f32>,
    // Drawn quad in input texels (the rectangle grown by the anti-aliasing margin).
    quad: vec4<f32>,
    // Solid colour, straight RGBA. Of a picture as it is kept: the pixel of it its
    // first texel is (x, y).
    color: vec4<f32>,
    // 1 / texture width, 1 / texture height, perpendicular AA scale along input x, y.
    src: vec4<f32>,
    // Matte texel origin in target texels (x, y) and valid matte size (w, h).
    matte: vec4<f32>,
    // Target texture size (w, h), opacity, integer channel maximum (0 for float).
    tgt: vec4<f32>,
    // Blend mode index, flags, matte mode, dissolve seed.
    mode: vec4<u32>,
    // Input texel -> mask region texel: u * xy + zw.
    mask_uv: vec4<f32>,
    // Mask value a + b * sample (x, y); z: the blend gamma (0: off).
    mask_val: vec4<f32>,
    // The mask's region in its atlas page (origin, size in texels).
    mask_clip: vec4<f32>,
    // Forward homography w row (input texel -> target texel), near-plane weight.
    fwd_w: vec4<f32>,
    // Inverse homography w row.
    inv_w: vec4<f32>,
    // Clip half-planes a * u + b * v + c >= 0 in input texels; w: coverage
    // reach past the cut in target pixels.
    clips: array<vec4<f32>, 4>,
    // Clip count, first motion sample, sample count, lighting record (vec4 index).
    extra: vec4<u32>,
    // FLAG_OCCLUDE: the plane's camera depth a·x + b·y + c at target texel
    // (x, y). |w|: 1 perspective (1 / depth), 2 orthographic (depth).
    // Negative draws the portion behind the models, positive the front.
    occl: vec4<f32>,
    // First texel of the mask's window (x, y): mask_uv gives texels of the
    // whole mask, its region holds the window.
    mask_win: vec4<f32>,
}

// One motion-blur placement: target texel -> input texel (rows of the inverse
// homography). 3D samples: inv_w.w = 1 / near. 2D samples: the inverse is
// affine (inv_w = (0, 0, 1)), so inv_w.xy carries the edge scales instead.
struct Sample {
    inv_x: vec4<f32>,
    inv_y: vec4<f32>,
    inv_w: vec4<f32>,
}

// Discriminants of BlendMode in blend.rs.
const MODE_DISSOLVE: u32 = 1u;
const MODE_DANCING_DISSOLVE: u32 = 2u;
const MODE_DARKEN: u32 = 3u;
const MODE_MULTIPLY: u32 = 4u;
const MODE_COLOR_BURN: u32 = 5u;
const MODE_CLASSIC_COLOR_BURN: u32 = 6u;
const MODE_LINEAR_BURN: u32 = 7u;
const MODE_DARKER_COLOR: u32 = 8u;
const MODE_ADD: u32 = 9u;
const MODE_LIGHTEN: u32 = 10u;
const MODE_SCREEN: u32 = 11u;
const MODE_COLOR_DODGE: u32 = 12u;
const MODE_CLASSIC_COLOR_DODGE: u32 = 13u;
const MODE_LINEAR_DODGE: u32 = 14u;
const MODE_LIGHTER_COLOR: u32 = 15u;
const MODE_OVERLAY: u32 = 16u;
const MODE_SOFT_LIGHT: u32 = 17u;
const MODE_HARD_LIGHT: u32 = 18u;
const MODE_LINEAR_LIGHT: u32 = 19u;
const MODE_VIVID_LIGHT: u32 = 20u;
const MODE_PIN_LIGHT: u32 = 21u;
const MODE_HARD_MIX: u32 = 22u;
const MODE_DIFFERENCE: u32 = 23u;
const MODE_CLASSIC_DIFFERENCE: u32 = 24u;
const MODE_EXCLUSION: u32 = 25u;
const MODE_SUBTRACT: u32 = 26u;
const MODE_DIVIDE: u32 = 27u;
const MODE_HUE: u32 = 28u;
const MODE_SATURATION: u32 = 29u;
const MODE_COLOR: u32 = 30u;
const MODE_LUMINOSITY: u32 = 31u;
const MODE_STENCIL_ALPHA: u32 = 32u;
const MODE_STENCIL_LUMA: u32 = 33u;
const MODE_SILHOUETTE_ALPHA: u32 = 34u;
const MODE_SILHOUETTE_LUMA: u32 = 35u;
const MODE_ALPHA_ADD: u32 = 36u;
const MODE_LUMINESCENT_PREMUL: u32 = 37u;

// The mode of a pipeline that blends in one; those for any read it from the
// draw. (The compiler leaves the others out: most of the shader.)
const ANY_MODE: u32 = 255u;
override MODE: u32 = 255u;

const FLAG_DRAFT: u32 = 4096u;
const FLAG_WIREFRAME: u32 = 8192u;
const FLAG_TEXTURE: u32 = 1u;
const FLAG_STRAIGHT: u32 = 2u;
const FLAG_MATTE: u32 = 4u;
const FLAG_DST: u32 = 8u;
const FLAG_PRESERVE: u32 = 16u;
const FLAG_CLAMP: u32 = 32u;
const FLAG_OPAQUE: u32 = 64u;
const FLAG_MASK: u32 = 128u;
const FLAG_PROJECTIVE: u32 = 256u;
const FLAG_MOTION: u32 = 512u;
const FLAG_LIT: u32 = 1024u;
// Motion blur: a lighting record per sample, back to back from extra.w.
const FLAG_LIT_SAMPLES: u32 = 2048u;
// A 3D plane over 3D models: t_matte holds the models' camera depth (hi, lo
// halves) and alpha (exec/mesh.rs); the plane goes under them where it is
// farther.
const FLAG_OCCLUDE: u32 = 16384u;
const FLAG_BICUBIC: u32 = 32768u;
const FLAG_AREA: u32 = 65536u;
const FLAG_HARD_MASK: u32 = 131072u;

// The layer's image is a picture as it is kept (`GpuImage::kept`).
override KEPT: bool = false;

struct Kept {
    // The pixel of the picture its first texel is: what is missing is transparent.
    at: vec2<i32>,
    // Its colour is not multiplied with alpha yet, as it has to be before texels
    // are mixed.
    straight: bool,
}

// As it was in a texture of half floats: Metal and Direct3D cut off what those
// have no room for. (`quantizeToF16` may round it.)
fn half_float(v: vec4<f32>) -> vec4<f32> {
    return bitcast<vec4<f32>>(bitcast<vec4<u32>>(v) & vec4<u32>(0xffffe000u));
}

// The texture units of Apple's GPUs mix half floats to a half float, the nearest.
override MIXES_TO_HALF: bool = false;

fn mixed(v: vec4<f32>) -> vec4<f32> {
    if !MIXES_TO_HALF { return v; }
    return half_float(bitcast<vec4<f32>>(bitcast<vec4<u32>>(v) + 0x1000u));
}

fn texel(p: vec2<i32>, kept: Kept) -> vec4<f32> {
    if !KEPT { return textureLoad(t_src, p, 0); }
    let q = p - kept.at;
    if any(q < vec2<i32>(0)) || any(q >= vec2<i32>(textureDimensions(t_src))) {
        return vec4<f32>(0.0);
    }
    let c = textureLoad(t_src, q, 0);
    return half_float(select(c, vec4<f32>(c.rgb * c.a, c.a), kept.straight));
}

// Whether nothing of a picture as it is kept is near `u`: `widths` source texels
// per target pixel.
fn nothing_near(u: vec2<f32>, widths: vec2<f32>, kept: Kept) -> bool {
    let far = 0.5 * max(widths, vec2<f32>(1.0)) + 2.0;
    let at = vec2<f32>(kept.at);
    return KEPT && (any(u < at - far)
        || any(u > at + vec2<f32>(textureDimensions(t_src)) + far));
}

// AE's bicubic layer sampling: Keys' cubic convolution with a = -0.75
// (matched to AE 26.2.1 renders of a magnified step).
fn keys_weight(x: f32) -> f32 {
    let a = -0.75;
    let t = abs(x);
    if t < 1.0 {
        return ((a + 2.0) * t - (a + 3.0)) * t * t + 1.0;
    }
    if t < 2.0 {
        return ((a * t - 5.0 * a) * t + 8.0 * a) * t - 4.0 * a;
    }
    return 0.0;
}

// The 4x4 texels around `u` (texel units of the bound source page), clamped
// to the content `rect` (x0, y0, x1, y1).
fn bicubic(u: vec2<f32>, rect: vec4<f32>, kept: Kept) -> vec4<f32> {
    let c = u - 0.5;
    let i0 = floor(c);
    let f = c - i0;
    let lo = vec2<i32>(rect.xy);
    let hi = max(vec2<i32>(rect.zw) - vec2<i32>(1), lo);
    var acc = vec4<f32>(0.0);
    for (var j = -1; j <= 2; j++) {
        let wy = keys_weight(f.y - f32(j));
        for (var i = -1; i <= 2; i++) {
            let wx = keys_weight(f.x - f32(i));
            let p = clamp(vec2<i32>(i0) + vec2<i32>(i, j), lo, hi);
            acc += wx * wy * texel(p, kept);
        }
    }
    return acc;
}

@group(0) @binding(0) var<storage, read> draws: array<Draw>;
@group(0) @binding(1) var<storage, read> samples: array<Sample>;
// Lighting records (light.rs `Lighting::pack`): P(u) = r0 u.x + r1 u.y + r2,
// normal + light count, eye + comp-space pixel size (> 0: per unit distance,
// < 0: constant), material (ambient, diffuse, specular, shininess), (metal,
// caster count, caster block offset); r0.w: the renderer (1: Advanced 3D, 2: the
// same of linear colours; its material's shininess is the roughness), r1.w: where
// its hidden light is (`mirrored_studio`; 0: none), r2.w: where that is one
// factor (`gain_at`; 0: it is not). Then 5 vec4s per light:
// position + kind (0 ambient, 1 parallel, 2 point, 3 spot), direction + falloff (0 none,
// 1 smooth, 2 inverse square), colour · intensity + radius, (cos outer,
// cos inner, falloff distance), (shadow darkness, diffusion); then 8 vec4s per
// shadow caster: plane, world -> layer px rows (2), rect, solid colour, atlas
// uv map, atlas uv clip, (opacity, transmission, layer px per comp px, kind).
@group(0) @binding(2) var<storage, read> lighting: array<vec4<f32>>;
@group(1) @binding(0) var t_src: texture_2d<f32>;
@group(1) @binding(1) var t_matte: texture_2d<f32>;
@group(1) @binding(2) var t_dst: texture_2d<f32>;
@group(1) @binding(3) var s_linear: sampler;
@group(1) @binding(4) var t_mask: texture_2d<f32>;
// Image shadow casters of the composite (exec/shadow.rs).
@group(1) @binding(5) var t_shadow: texture_2d<f32>;
@group(1) @binding(6) var t_area: texture_2d<f32>;

struct VsOut {
    @builtin(position) pos: vec4<f32>,
    @location(0) @interpolate(flat) draw: u32,
}

// Corner `vi` of the quad of `d`, in texels of its input: two triangles over the
// corners (x0, y0) (x1, y0) (x0, y1) | (x0, y1) (x1, y0) (x1, y1).
fn corner(d: Draw, vi: u32) -> vec2<f32> {
    let cx = vi == 1u || vi == 4u || vi == 5u;
    let cy = vi == 2u || vi == 3u || vi == 5u;
    return vec2<f32>(select(d.quad.x, d.quad.z, cx), select(d.quad.y, d.quad.w, cy));
}

fn corner_place(d: Draw, vi: u32) -> vec4<f32> {
    let p = vec3<f32>(corner(d, vi), 1.0);
    // Homogeneous target position (w = 1 for affine draws).
    var t = vec2<f32>(dot(d.fwd_x.xyz, p), dot(d.fwd_y.xyz, p));
    var w = dot(d.fwd_w.xyz, p);
    if d.mode.x == MODE_STENCIL_ALPHA || d.mode.x == MODE_STENCIL_LUMA {
        // Outside the source a stencil clears the entire underlying composite.
        let cx = vi == 1u || vi == 4u || vi == 5u;
        let cy = vi == 2u || vi == 3u || vi == 5u;
        t = vec2<f32>(select(0.0, d.tgt.x, cx), select(0.0, d.tgt.y, cy));
        w = 1.0;
    }
    // z = (w - near) / 2 keeps 0 <= z <= w only in front of the near plane.
    return vec4<f32>(t.x / d.tgt.x * 2.0 - w, w - t.y / d.tgt.y * 2.0, 0.5 * (w - d.fwd_w.w), w);
}

@vertex
fn vs_main(@builtin(vertex_index) vi: u32, @builtin(instance_index) ii: u32) -> VsOut {
    var out: VsOut;
    out.pos = corner_place(draws[ii], vi);
    out.draw = ii;
    return out;
}

fn luma(c: vec3<f32>) -> f32 {
    // Rec.601 weights (AE-CMP-034).
    return dot(c, vec3<f32>(0.299, 0.587, 0.114));
}

// 1 - (1 - b) / s, but 0 where that is 0 or less for colours from 0 to 1. AE
// goes on past them in float projects (AE-CMP-016).
fn burn(b: vec3<f32>, s: vec3<f32>) -> vec3<f32> {
    let rest = 1.0 - b;
    let none = s == vec3<f32>(0);
    let burnt = select(1.0 - rest / select(s, vec3<f32>(1), none), vec3<f32>(0), rest >= s);
    return select(burnt, step(abs(rest), vec3<f32>(1e-5)), none);
}

fn dodge(b: vec3<f32>, s: vec3<f32>) -> vec3<f32> {
    return 1.0 - burn(1.0 - b, 1.0 - s);
}

fn hard_light(b: vec3<f32>, s: vec3<f32>) -> vec3<f32> {
    return select(1.0 - 2.0 * (1.0 - b) * (1.0 - s), 2.0 * b * s, s <= vec3<f32>(0.5));
}

fn sat(c: vec3<f32>) -> f32 {
    return max(c.r, max(c.g, c.b)) - min(c.r, min(c.g, c.b));
}

fn set_sat(c: vec3<f32>, s: f32) -> vec3<f32> {
    let range = sat(c);
    if range == 0.0 { return vec3<f32>(0); }
    return (c - min(c.r, min(c.g, c.b))) * (s / range);
}

// `c` as light as `light`, and within 0 to 1 at that light. One lighter than 1
// comes in float projects: AE then has the colour's largest channel at 1 and the
// others above it (AE-CMP-026). (Greys have nothing to bring within.)
fn set_lum(c: vec3<f32>, light: f32, levels: f32) -> vec3<f32> {
    var v = c + (light - luma(c));
    let lo = min(v.r, min(v.g, v.b));
    if lo < 0.0 && light - lo > 1e-5 { v = light + (v - light) * (light / (light - lo)); }
    let hi = max(v.r, max(v.g, v.b));
    if hi > 1.0 && hi - light > 1e-5 { v = light + (v - light) * ((1.0 - light) / (hi - light)); }
    return select(v, saturate(v), levels > 0.0);
}

// How light Darker and Lighter Color find a colour: AE rounds it to the
// project's `levels` (AE-CMP-017).
fn tone(c: vec3<f32>, levels: f32) -> f32 {
    return select(luma(c), floor(luma(c) * levels + 0.5), levels > 0.0);
}

// Straight-colour overlap functions in AE menu order (AE-CMP-015 through 026).
// `levels`: the values of an integer project's channel, 0 in float.
fn blend(mode: u32, b: vec3<f32>, s: vec3<f32>, levels: f32) -> vec3<f32> {
    switch mode {
        case MODE_DARKEN: { return min(b, s); }
        case MODE_MULTIPLY: { return b * s; }
        case MODE_COLOR_BURN: { return burn(b, s); }
        case MODE_LINEAR_BURN: { return max(b + s - 1.0, vec3<f32>(0)); }
        case MODE_DARKER_COLOR: { return select(b, s, tone(s, levels) < tone(b, levels)); }
        case MODE_ADD: { return b + s; }
        case MODE_LIGHTEN: { return max(b, s); }
        case MODE_SCREEN: { return b + s - b * s; }
        case MODE_COLOR_DODGE: { return select(dodge(b, s), vec3<f32>(0), b == vec3<f32>(0)); }
        case MODE_LINEAR_DODGE: { return b + s; }
        case MODE_LIGHTER_COLOR: { return select(b, s, tone(s, levels) > tone(b, levels)); }
        case MODE_OVERLAY: { return hard_light(s, b); }
        case MODE_SOFT_LIGHT: {
            let d = select(sqrt(max(b, vec3<f32>(0))), ((16.0 * b - 12.0) * b + 4.0) * b, b <= vec3<f32>(0.25));
            let v = select(b + (2.0 * s - 1.0) * (d - b), b - (1.0 - 2.0 * s) * b * (1.0 - b), s <= vec3<f32>(0.5));
            // What is below 0 or above 1 stays.
            return select(v, b, abs(b - 0.5) > vec3<f32>(0.5));
        }
        case MODE_HARD_LIGHT: { return hard_light(b, s); }
        case MODE_LINEAR_LIGHT: { return b + 2.0 * s - 1.0; }
        case MODE_VIVID_LIGHT: {
            // Black burns white, too, and white dodges black.
            let light = select(dodge(b, 2.0 * s - 1.0), vec3<f32>(1), (s >= vec3<f32>(1)) & (b == vec3<f32>(0)));
            let dark = select(burn(b, 2.0 * s), vec3<f32>(0), s == vec3<f32>(0));
            return select(light, dark, s <= vec3<f32>(0.5));
        }
        case MODE_PIN_LIGHT: { return select(max(b, 2.0 * s - 1.0), min(b, 2.0 * s), s <= vec3<f32>(0.5)); }
        case MODE_HARD_MIX: {
            // Exactly 1 together: as what is below is itself.
            let over = b + s - 1.0;
            if levels > 0.0 {
                let steps = floor(over * levels + 0.5);
                return select(step(vec3<f32>(1), steps), step(vec3<f32>(0.5), b), steps == vec3<f32>(0));
            }
            return saturate(b + over * 1e5);
        }
        case MODE_DIFFERENCE: { return abs(b - s); }
        case MODE_EXCLUSION: { return b + s - 2.0 * b * s; }
        case MODE_SUBTRACT: { return b - s; }
        case MODE_DIVIDE: {
            if levels > 0.0 { return select(select(vec3<f32>(0), vec3<f32>(1), b > vec3<f32>(0)), b / s, s > vec3<f32>(0)); }
            // (The least AE divides by.)
            let least = vec3<f32>(1.8189895e-6);
            return b / select(s, least, abs(s) < least);
        }
        case MODE_HUE: { return set_lum(set_sat(s, sat(b)), luma(b), levels); }
        case MODE_SATURATION: { return set_lum(set_sat(b, sat(s)), luma(b), levels); }
        case MODE_COLOR: { return set_lum(s, luma(b), levels); }
        case MODE_LUMINOSITY: { return set_lum(b, luma(s), levels); }
        default: { return s; }
    }
}

// AE-CMP-026: for partial alpha, AE takes the base colour from the
// destination-over-source composite before transferring hue/saturation/luma.
fn component_mix(mode: u32, src: vec3<f32>, back: vec3<f32>, a: f32, ab: f32, levels: f32) -> vec4<f32> {
    var opacity = a;
    var base_alpha = ab;
    var bp = back * ab;
    var union_alpha = a + ab * (1.0 - a);
    if levels > 0.0 {
        opacity = floor(a * levels + 0.5) / levels;
        base_alpha = floor(ab * levels + 0.5) / levels;
        bp = floor(back * base_alpha * levels + 0.5) / levels;
        union_alpha = floor((opacity + base_alpha * (1.0 - opacity)) * levels + 0.5) / levels;
    }
    if union_alpha <= 0.0 { return vec4<f32>(0); }
    var base = (bp + src * opacity * (1.0 - base_alpha)) / union_alpha;
    if levels > 0.0 { base = floor(base * levels + 0.5) / levels; }
    let transferred = blend(mode, base, src, levels);
    return vec4<f32>(union_alpha * mix(base, transferred, opacity), union_alpha);
}

fn noise(pixel: vec2<u32>, seed: u32) -> f32 {
    var h = seed ^ (pixel.x * 0x9e3779b9u) ^ (pixel.y * 0x85ebca6bu);
    h = (h ^ (h >> 16u)) * 0x7feb352du;
    h = (h ^ (h >> 15u)) * 0x846ca68bu;
    return f32((h ^ (h >> 16u)) >> 8u) / 16777216.0;
}

// A layer's pixel at target position p for one placement of the layer (rows
// ix, iy, iw of the target texel -> input texel map): premultiplied colour, the
// raw texel colour (Luminescent Premul) and the coverage factor k (edge ramps,
// mask, 3D clip lines; not opacity or matte).
struct Px {
    src: vec4<f32>,
    light: vec3<f32>,
    k: f32,
}

// GLSL smoothstep that also handles e0 == e1 (a hard step) and e0 > e1.
fn step_smooth(e0: f32, e1: f32, x: f32) -> f32 {
    if e0 == e1 { return select(0.0, 1.0, x >= e0); }
    let t = clamp((x - e0) / (e1 - e0), 0.0, 1.0);
    return t * t * (3.0 - 2.0 * t);
}

// AE's Classic 3D lighting (AE-CMP-436, light.rs `shade`) of straight colour
// `c` at input texel `u`, from the lighting record at `o`.
struct Shaded {
    color: vec3<f32>,
    // The share of the shadow-casting lights' diffuse light the layer's
    // shadows take away (Accepts Shadows: Only shows just that).
    shadow: f32,
}

// The four texels around the corner `c` (whole numbers) of a mask region
// (origin, size): left and right above, left and right below; 0 outside it.
fn mask_four(c: vec2<f32>, region: vec4<f32>) -> vec4<f32> {
    let uv = (c + region.xy) / vec2<f32>(textureDimensions(t_mask));
    let t = textureGather(0, t_mask, s_linear, uv).wzxy;
    let x = step(vec2<f32>(0.5), vec2<f32>(c.x, c.x + 1.0)) * step(vec2<f32>(c.x, c.x + 1.0), region.zz);
    let y = step(vec2<f32>(0.5), vec2<f32>(c.y, c.y + 1.0)) * step(vec2<f32>(c.y, c.y + 1.0), region.ww);
    return t * x.xyxy * y.xxyy;
}

// A mask region read bilinearly at region texel `m`, half a texel into its
// zero gutter and no further. From region texels, not page uv: the same mask
// reads the same wherever the atlas put it.
fn mask_sample(m: vec2<f32>, region: vec4<f32>) -> f32 {
    let p = clamp(m, vec2<f32>(-0.5), region.zw + 0.5) - 0.5;
    let i = floor(p);
    let f = p - i;
    let t = mask_four(i + 1.0, region);
    return mix(mix(t.x, t.y, f.x), mix(t.z, t.w, f.x), f.y);
}

// The average of a mask region under a box `w` texels wide (1 to 2) centred
// on region texel `m`: what a pixel shows of a mask drawn on smaller ones.
fn mask_area(m: vec2<f32>, w: vec2<f32>, region: vec4<f32>) -> f32 {
    let a = clamp(m - 0.5 * w, vec2<f32>(0.0), region.zw);
    let b = clamp(m + 0.5 * w, a, region.zw);
    let i = floor(a);
    // Its shares of the three texels it can lie on, along each axis.
    let first = min(b, i + 1.0) - a;
    let next = clamp(b - i - 1.0, vec2<f32>(0.0), vec2<f32>(1.0));
    let last = clamp(b - i - 2.0, vec2<f32>(0.0), vec2<f32>(1.0));
    let t = mask_four(i + 1.0, region);
    let right = mask_four(i + vec2<f32>(3.0, 1.0), region);
    let below = mask_four(i + vec2<f32>(1.0, 3.0), region);
    let corner = mask_four(i + 3.0, region).x;
    let x = vec2<f32>(first.x, next.x);
    let rows = vec3<f32>(
        dot(t.xy, x) + right.x * last.x,
        dot(t.zw, x) + right.z * last.x,
        dot(below.xy, x) + corner * last.x,
    );
    return dot(rows, vec3<f32>(first.y, next.y, last.y)) / (w.x * w.y);
}

// Advanced 3D's hidden light as the layer of the record at `o` mirrors it in
// direction `r`: from its block at `h` (its strength by channel and what a matt
// layer gets; six soft lights: where and how narrow; how strong they are).
fn mirrored_studio(h: u32, r: vec3<f32>) -> f32 {
    var sum = 0.0;
    for (var i = 0u; i < 6u; i++) {
        let l = lighting[h + 1u + i];
        sum += lighting[h + 7u + i / 4u][i % 4u] * exp(l.w * (dot(r, l.xyz) - 1.0));
    }
    return sum;
}

// Vec4s of `mirrored_studio` and `gain_at` in an Advanced 3D record.
const ADVANCED_VEC4S: u32 = 13u;

// The factor of Advanced 3D's hidden light at `p` of a layer (-1 to 1), by its
// rows (light.rs `Lighting::smooth_gain`).
fn gain_at(p: vec2<f32>, a: vec4<f32>, b: vec4<f32>, c: vec4<f32>) -> vec3<f32> {
    let xx = p.x * p.x;
    let yy = p.y * p.y;
    let green = a.x + a.y * p.x + a.z * p.y + a.w * xx + b.x * p.x * p.y + b.y * yy
        + (b.z * p.x + b.w * p.y) * xx + (c.x * p.x + c.y * p.y) * yy;
    return green * vec3<f32>(c.z, 1.0, c.w);
}

// Color `c` by that factor. Of display values, sRGB's curve there and back is a
// factor, too, but for its straight part next to black.
fn tinted(c: vec3<f32>, gain: vec3<f32>, linear: bool) -> vec3<f32> {
    if linear { return c * gain; }
    let curved = (c + 0.055) * gain - 0.055;
    // (gain to the power of 2.4, near enough for the darkest colors.)
    let straight = c * gain * gain * sqrt(max(gain, vec3<f32>(0.0)));
    return max(select(max(curved, straight), min(curved, straight), gain > vec3<f32>(1.0)), vec3<f32>(0.0));
}

fn shade(o: u32, u: vec2<f32>, c: vec3<f32>) -> Shaded {
    if lighting[o + 2u].w > 0.0 {
        let h = o + u32(lighting[o + 2u].w);
        let at = (u - lighting[h].xy) * lighting[h].zw;
        let gain = gain_at(at, lighting[h + 1u], lighting[h + 2u], lighting[h + 3u]);
        return Shaded(tinted(c, gain, lighting[o].w > 1.0), 0.0);
    }
    let p = lighting[o].xyz * u.x + lighting[o + 1u].xyz * u.y + lighting[o + 2u].xyz;
    let header = lighting[o + 3u];
    let eye = lighting[o + 4u];
    let v = normalize(eye.xyz - p);
    let pixel = select(-eye.w, eye.w * length(eye.xyz - p), eye.w > 0.0);
    let mat = lighting[o + 5u];
    var n = header.xyz;
    if dot(n, v) < 0.0 { n = -n; }
    var amb = vec3<f32>(0.0);
    var diff = vec3<f32>(0.0);
    var spec = vec3<f32>(0.0);
    var free = 0.0;
    var kept = 0.0;
    let count = u32(header.w);
    let renderer = lighting[o].w;
    let rough2 = mat.w * mat.w;
    for (var i = 0u; i < count; i++) {
        let b = o + 7u + 5u * i;
        let l0 = lighting[b];
        let l1 = lighting[b + 1u];
        let l2 = lighting[b + 2u];
        let l3 = lighting[b + 3u];
        let l4 = lighting[b + 4u];
        let kind = u32(l0.w);
        if kind == 4u { continue; }
        if kind == 0u {
            amb += select(l2.rgb, lamp(l2.rgb * mat.x), renderer > 0.0);
            continue;
        }
        var to_light: vec3<f32>;
        var dist: f32;
        if kind == 1u {
            to_light = -l1.xyz;
            dist = dot(p - l0.xyz, l1.xyz);
        } else {
            let t = l0.xyz - p;
            dist = length(t);
            to_light = t / max(dist, 1e-6);
        }
        let nl = dot(n, to_light);
        if nl <= 0.0 { continue; }
        var atten = 1.0;
        let falloff = u32(l1.w);
        if falloff == 1u {
            atten = 1.0 - step_smooth(l2.w, l2.w + l3.z, dist);
        } else if falloff == 2u && dist > l2.w {
            atten = (l2.w / dist) * (l2.w / dist);
        }
        if kind == 3u {
            atten *= step_smooth(l3.x, l3.y, dot(l1.xyz, -to_light));
        }
        var k = l2.rgb * atten;
        if l4.x > 0.0 {
            let full = dot(k * nl, vec3<f32>(0.2126, 0.7152, 0.0722));
            if l4.z >= 0.0 {
                // The layer's shadow map (shadowmap.wgsl): slot l4.z of
                // l4.w × l3.w texels; the transform sits in the casters' place.
                let xf = lighting[o + u32(lighting[o + 6u].z)];
                let t = vec2<f32>(u.x * xf.x + xf.y, u.y * xf.z + xf.w);
                let size = vec2<f32>(l4.w, l3.w);
                let q = vec2<f32>(l4.z * l4.w, 0.0) + clamp(t, vec2<f32>(0.5), size - 0.5);
                k *= textureSampleLevel(t_shadow, s_linear, q / vec2<f32>(textureDimensions(t_shadow)), 0.0).rgb;
            } else {
                k *= shadow(o, p, u, i, l0, l1, l4, pixel);
            }
            free += full;
            kept += dot(k * nl, vec3<f32>(0.2126, 0.7152, 0.0722));
        }
        let nh = max(dot(n, normalize(to_light + v)), 1e-8);
        if renderer > 0.0 {
            let got = from_lamp(k * nl, nh, rough2 * rough2, rough2);
            diff += got.matte;
            spec += got.mirrored;
            continue;
        }
        diff += k * nl;
        spec += k * select(pow(nh, mat.w), 1.0, mat.w <= 0.0);
    }
    if renderer > 0.0 {
        let h = u32(lighting[o + 1u].w);
        if h > 0u {
            let got = from_studio(lighting[o + h].w, mirrored_studio(o + h, reflect(-v, n)), rough2);
            diff += lighting[o + h].rgb * got.matte;
            spec += lighting[o + h].rgb * got.mirrored;
        }
        let base = select(c, from_display(c), renderer < 2.0);
        let metal = lighting[o + 6u].x;
        let rest = 1.0 - metal;
        let front = mirror_front(base, metal, 0.04, mat.z, rough2);
        let mirror = mirror_at(front, rough2, max(dot(n, v), 1e-4));
        let light = base * (amb + (1.0 - mirror) * rest * mat.y * diff) + mirror * spec;
        var out: Shaded;
        out.color = select(light, to_display(light), renderer < 2.0);
        out.shadow = select(0.0, clamp(1.0 - kept / free, 0.0, 1.0), free > 0.0);
        return out;
    }
    let spec_color = mix(vec3<f32>(1.0), c, lighting[o + 6u].x);
    var out: Shaded;
    out.color = max(c * (mat.x * amb + mat.y * diff) + mat.z * spec_color * spec, vec3<f32>(0.0));
    out.shadow = select(0.0, clamp(1.0 - kept / free, 0.0, 1.0), free > 0.0);
    return out;
}

// Each cell is the sum of a power-of-two square in the original source.
// Weight partial cells by the covered fraction of their actual content,
// including the smaller cells on the right and bottom. A footprint covering
// the entire layer reads just the last level, with no edge approximation.
fn large_area(a: vec2<f32>, b: vec2<f32>, rect: vec4<f32>) -> vec4<f32> {
    let last = i32(textureNumLevels(t_area)) - 1;
    let extent = b - a;
    let level = select(clamp(i32(ceil(log2(max(extent.x, extent.y) / 128.0))), 0, last),
                       last, all(a == rect.xy) && all(b == rect.zw));
    let span = f32(4u << u32(level));
    let origin = floor(rect.xy);
    let first = vec2<i32>(floor((a - origin) / span));
    let end = vec2<i32>(ceil((b - origin) / span));
    var sum = vec4<f32>(0.0);
    for (var y = first.y; y < end.y; y++) {
        for (var x = first.x; x < end.x; x++) {
            let cell = vec2<i32>(x, y);
            let p = origin + vec2<f32>(cell) * span;
            let lo = max(p, rect.xy);
            let hi = min(p + span, rect.zw);
            let fraction = (min(hi, b) - max(lo, a)) / (hi - lo);
            sum += textureLoad(t_area, cell, level) * (fraction.x * fraction.y);
        }
    }
    return sum;
}

// `GpuContext::loads_edge_texels`.
override LOAD_EDGE_TEXELS: bool = false;

// Bilinear interpolation of the layer's image at `q`, in texels, at most half
// a texel within `end`, where its content ends. With `LOAD_EDGE_TEXELS` a
// lookup that reached the texel beyond, if with weight 0, loads its texels,
// weighted in the 1/256 steps of the filter.
fn src_linear(q: vec2<f32>, end: vec2<f32>, inv_size: vec2<f32>, kept: Kept) -> vec4<f32> {
    let last = ceil(end) - 1.0;
    // (The coordinates of 16384 texels are good to 1/200.)
    if !KEPT && (!LOAD_EDGE_TEXELS || all(q < last + (0.5 - 1.0 / 64.0))) {
        return textureSampleLevel(t_src, s_linear, q * inv_size, 0.0);
    }
    if KEPT { return kept_linear(q, inv_size, kept); }
    let first = floor(q - 0.5);
    let f = round((q - 0.5 - first) * 256.0) / 256.0;
    let a = vec2<i32>(first);
    let b = vec2<i32>(min(first + 1.0, last));
    return mix(
        mix(textureLoad(t_src, a, 0), textureLoad(t_src, vec2<i32>(b.x, a.y), 0), f.x),
        mix(textureLoad(t_src, vec2<i32>(a.x, b.y), 0), textureLoad(t_src, b, 0), f.x),
        f.y,
    );
}

// The same of a picture as it is kept: the texels are not what is mixed.
fn kept_linear(q: vec2<f32>, inv_size: vec2<f32>, kept: Kept) -> vec4<f32> {
    // Rounded as the texture units round it.
    let at = (q * inv_size) * round(1.0 / inv_size) - 0.5;
    let first = floor(at);
    let f = round((at - first) * 256.0) / 256.0;
    let corner = first - vec2<f32>(kept.at) + 1.0;
    let size = vec2<f32>(textureDimensions(t_src));
    // (Beyond its ends are transparent texels, or those that weigh nothing.)
    if all(f == vec2<f32>(0.0)) {
        // Drawn as large as it is, on whole pixels: most of them.
        let c = textureSampleLevel(t_src, s_linear, (corner - 0.5) / size, 0.0);
        return half_float(select(c, vec4<f32>(c.rgb * c.a, c.a), kept.straight));
    }
    let uv = corner / size;
    let a = textureGather(3, t_src, s_linear, uv);
    let m = select(vec4<f32>(1.0), a, kept.straight);
    let w = vec4<f32>(1.0 - f.x, f.x, f.x, 1.0 - f.x) * vec4<f32>(f.y, f.y, 1.0 - f.y, 1.0 - f.y);
    return mixed(vec4<f32>(
        dot(half_float(textureGather(0, t_src, s_linear, uv) * m), w),
        dot(half_float(textureGather(1, t_src, s_linear, uv) * m), w),
        dot(half_float(textureGather(2, t_src, s_linear, uv) * m), w),
        dot(half_float(a), w),
    ));
}

// AE's Best-quality minification (measured in AE 26.2.1 at 10 to 80 %,
// rotated, anisotropic, off the pixel grid): every source texel under a box
// `widths` texels wide along the source axes, centred on the pixel, weighted
// by the area of it the box covers; texels outside the content `rect` count
// as transparent, so the result carries the layer's edge coverage (one texel
// wide, the box is bilinear interpolation with a transparent border). Two
// neighbouring texels are read with one bilinear lookup at the point that
// weights them as the box does: 3 × 3 lookups at 25 %. A `straight` source's
// colour is the average over the part inside (it is premultiplied after).
fn area_sample(u: vec2<f32>, widths: vec2<f32>, rect: vec4<f32>, inv_size: vec2<f32>, kept: Kept, reduced: bool) -> vec4<f32> {
    let straight = kept.straight && !KEPT;
    let w = max(widths, vec2<f32>(1.0));
    let a = max(u - 0.5 * w, rect.xy);
    let b = min(u + 0.5 * w, rect.zw);
    if any(b <= a) {
        return vec4<f32>(0.0);
    }
    let extent = b - a;
    if reduced && extent.x * extent.y > 4096.0 {
        return area_value(large_area(a, b, rect), w, a, b, straight);
    }
    let first = floor(a);
    let count = vec2<i32>(ceil(b) - first);
    var acc = vec4<f32>(0.0);
    for (var gy = 0; gy < count.y; gy += 2) {
        let y = first.y + f32(gy);
        let wy0 = min(b.y, y + 1.0) - max(a.y, y);
        let wy1 = select(0.0, min(b.y, y + 2.0) - (y + 1.0), gy + 1 < count.y);
        let py = y + 0.5 + wy1 / (wy0 + wy1);
        for (var gx = 0; gx < count.x; gx += 2) {
            let x = first.x + f32(gx);
            let wx0 = min(b.x, x + 1.0) - max(a.x, x);
            let wx1 = select(0.0, min(b.x, x + 2.0) - (x + 1.0), gx + 1 < count.x);
            let px = x + 0.5 + wx1 / (wx0 + wx1);
            acc += src_linear(vec2<f32>(px, py), rect.zw, inv_size, kept) * ((wx0 + wx1) * (wy0 + wy1));
        }
    }
    return area_value(acc, w, a, b, straight);
}

fn area_value(acc: vec4<f32>, w: vec2<f32>, a: vec2<f32>, b: vec2<f32>, straight: bool) -> vec4<f32> {
    let area = w.x * w.y;
    if straight {
        let inside = (b.x - a.x) * (b.y - a.y);
        return vec4<f32>(acc.rgb / inside, acc.a / area);
    }
    return acc / area;
}

// What opaque texels cover whole is opaque. GPUs filter textures to about
// 1/8192: between opaque texels Apple's return an alpha of 0.9999, which
// would let what is below through, and be stored as a half float below 1.
fn whole(a: f32) -> f32 {
    return select(a, 1.0, a > 0.9997);
}

// `d` is draw `di`, loaded once by the caller (motion blur calls this per
// sample); `k_affine` are the edge scales of an affine placement; `lit` turns
// on lighting (a constant at each call site, so plain draws compile without).
fn layer_px(d: Draw, di: u32, p: vec2<f32>, ix: vec4<f32>, iy: vec4<f32>, iw: vec4<f32>, projective: bool, k_affine: vec2<f32>, lit: bool, rec: u32) -> Px {
    let flags = d.mode.y;
    let hp = vec3<f32>(p, 1.0);
    var out: Px;
    var u: vec2<f32>;
    var du_dx: vec2<f32>;
    var du_dy: vec2<f32>;
    // Target pixels per input texel across the edges x = const and y = const.
    var kxy: vec2<f32>;
    if projective {
        let uh = vec3<f32>(dot(ix.xyz, hp), dot(iy.xyz, hp), dot(iw.xyz, hp));
        // uh.z = 1 / camera depth: nothing at or behind the near plane.
        if iw.w > 0.0 && (uh.z <= 0.0 || uh.z > iw.w) { return out; }
        u = uh.xy / uh.z;
        du_dx = (vec2<f32>(ix.x, iy.x) - u * iw.x) / uh.z;
        du_dy = (vec2<f32>(ix.y, iy.y) - u * iw.y) / uh.z;
        let gx = length(vec2<f32>(du_dx.x, du_dy.x));
        let gy = length(vec2<f32>(du_dx.y, du_dy.y));
        kxy = 1.0 / max(vec2<f32>(gx, gy), vec2<f32>(1e-20));
    } else {
        u = vec2<f32>(dot(ix.xyz, hp), dot(iy.xyz, hp));
        du_dx = vec2<f32>(ix.x, iy.x);
        du_dy = vec2<f32>(ix.y, iy.y);
        kxy = k_affine;
    }

    // Edge coverage, matching AE's resampling of a layer's raster: the edge ramps
    // over max(1 target pixel, 1 source texel) – a box filter when the layer is
    // drawn at or below its size, bilinear magnification with a transparent
    // border when it is enlarged. Edge distances are measured perpendicular, in
    // target pixels, then in units of that footprint.
    let footprint = max(vec2<f32>(1.0), kxy);
    let dl = (u - d.rect.xy) * kxy / footprint;
    let dr = (d.rect.zw - u) * kxy / footprint;
    let cov2 = clamp(min(dl, vec2<f32>(0.5)) + min(dr, vec2<f32>(0.5)), vec2<f32>(0.0), vec2<f32>(1.0));
    var k = whole(cov2.x * cov2.y);
    // Draft quality has no soft edges, wireframes neither (AE 26.2.1).
    if (flags & (FLAG_DRAFT | FLAG_WIREFRAME)) != 0u { k = step(0.5, k); }
    if k <= 0.0 { return out; }

    var src: vec4<f32>;
    var light: vec3<f32>;
    if (flags & FLAG_WIREFRAME) != 0u {
        // A white line one pixel wide around the layer, and in 2D its diagonals:
        // one pixel of each column, or each row of a steep one.
        let step_u = max(abs(du_dx), abs(du_dy));
        let edge = min(u - d.rect.xy, d.rect.zw - u) / step_u;
        var on = min(edge.x, edge.y) < 1.0;
        if !projective {
            let size = d.rect.zw - d.rect.xy;
            let at = (u - d.rect.xy) / size;
            let gx = du_dx / size;
            let gy = du_dy / size;
            let down = max(abs(gx.x - gx.y), abs(gy.x - gy.y));
            let up = max(abs(gx.x + gx.y), abs(gy.x + gy.y));
            on = on || abs(at.x - at.y) < 0.5 * down || abs(at.x + at.y - 1.0) < 0.5 * up;
        }
        k = select(0.0, k, on);
        src = vec4<f32>(1.0);
        light = src.rgb;
    } else if (flags & FLAG_TEXTURE) != 0u {
        // Minified layers average the source over the pixel's footprint as
        // AE does (`area_sample`); others take one sample.
        // Lookups stay half a texel inside the content, so texels beyond it
        // (pooled textures are larger) never bleed in: edges come from the
        // coverage ramp alone, alike on all four sides.
        let lo = d.rect.xy + 0.5;
        let hi = max(d.rect.zw - 0.5, lo);
        // Source texels per target pixel along each source axis.
        let widths = 1.0 / kxy;
        let minified = any(widths > vec2<f32>(1.0));
        let kept = Kept(vec2<i32>(d.color.xy), (flags & FLAG_STRAIGHT) != 0u);
        if nothing_near(u, widths, kept) { return out; }
        if (flags & FLAG_DRAFT) != 0u {
            src = texel(vec2<i32>(floor(clamp(u, lo, hi))), kept);
        } else if !minified && (flags & FLAG_BICUBIC) != 0u {
            src = max(bicubic(clamp(u, lo, hi), d.rect, kept), vec4<f32>(0.0));
        } else if !minified {
            src = src_linear(clamp(u, lo, hi), d.rect.zw, d.src.xy, kept);
        } else {
            src = area_sample(u, widths, d.rect, d.src.xy, kept, (flags & FLAG_AREA) != 0u);
            // The box already weighs the layer's edge.
            k = 1.0;
        }
        src.a = whole(src.a);
        light = src.rgb;
        if (flags & FLAG_STRAIGHT) != 0u && !KEPT {
            src = vec4<f32>(src.rgb * src.a, src.a);
        }
        if (flags & FLAG_OPAQUE) != 0u {
            src.a = 1.0;
        }
    } else {
        light = d.color.rgb;
        src = vec4<f32>(d.color.rgb * d.color.a, d.color.a);
    }
    if lit && src.a > 0.0 {
        let shaded = shade(rec, u, src.rgb / src.a);
        if lighting[rec + 6u].w > 0.5 {
            // Accepts Shadows: Only: just the darkness of the shadows on it.
            src = vec4<f32>(0.0, 0.0, 0.0, src.a * shaded.shadow);
            light = vec3<f32>(0.0);
        } else {
            var c = shaded.color;
            if (flags & FLAG_CLAMP) != 0u { c = min(c, vec3<f32>(1.0)); }
            src = vec4<f32>(c * src.a, src.a);
            light = c;
        }
    }

    // Layer masks (AE-CMP-038): the combined mask, or one mask's coverage with
    // its value transform, in layer space.
    if (flags & FLAG_MASK) != 0u {
        let m = u * d.mask_uv.xy + d.mask_uv.zw - d.mask_win.xy;
        // Mask texels per target pixel along the layer's axes.
        let w = abs(d.mask_uv.xy) / kxy;
        var mv: f32;
        if any(w > vec2<f32>(1.001)) {
            mv = mask_area(m, clamp(w, vec2<f32>(1.0), vec2<f32>(2.0)), d.mask_clip);
        } else {
            mv = mask_sample(m, d.mask_clip);
        }
        // (AE 26.2.1: all of a pixel the mask reaches into.)
        if (flags & FLAG_HARD_MASK) != 0u { mv = step(0.03, mv); }
        k = k * clamp(d.mask_val.x + d.mask_val.y * mv, 0.0, 1.0);
    }
    // Pieces of 3D layers cut at intersections (AE-CMP-405): the piece drawn
    // first reaches c.w pixels past the cut, the one drawn over it
    // anti-aliases it, so a cut never leaves a see-through seam.
    let clip_count = min(d.extra.x, 4u);
    for (var i = 0u; i < clip_count; i++) {
        let c = draws[di].clips[i];
        let g = vec2<f32>(dot(c.xy, du_dx), dot(c.xy, du_dy));
        k = k * clamp((dot(c.xy, u) + c.z) / max(length(g), 1e-20) + 0.5 + c.w, 0.0, 1.0);
    }
    out.src = src;
    out.light = light;
    out.k = k;
    return out;
}

@fragment
fn fs_main(in: VsOut) -> @location(0) vec4<f32> {
    let d = draws[in.draw];
    let px = layer_px(d, in.draw, in.pos.xy, d.inv_x, d.inv_y, d.inv_w, (d.mode.y & FLAG_PROJECTIVE) != 0u, d.src.zw, false, 0u);
    return finish(d, in.pos.xy, px.src, px.light, px.k);
}

// A mask that hides colours without taking them away: under an alpha of 0 they stay as
// they are, not multiplied with it.
@fragment
fn fs_hiding(in: VsOut) -> @location(0) vec4<f32> {
    let d = draws[in.draw];
    let px = layer_px(d, in.draw, in.pos.xy, d.inv_x, d.inv_y, d.inv_w, (d.mode.y & FLAG_PROJECTIVE) != 0u, d.src.zw, false, 0u);
    let c = finish(d, in.pos.xy, px.src, px.light, px.k);
    if c.a > 0.0 { return c; }
    let straight = (d.mode.y & FLAG_TEXTURE) == 0u || (d.mode.y & FLAG_STRAIGHT) != 0u && !KEPT;
    return vec4<f32>(select(px.light / max(px.src.a, 1e-6), px.light, straight), 0.0);
}

// Lit 3D layers (their own pipeline).
@fragment
fn fs_lit(in: VsOut) -> @location(0) vec4<f32> {
    let d = draws[in.draw];
    let px = layer_px(d, in.draw, in.pos.xy, d.inv_x, d.inv_y, d.inv_w, (d.mode.y & FLAG_PROJECTIVE) != 0u, d.src.zw, true, d.extra.w);
    return finish(d, in.pos.xy, px.src, px.light, px.k);
}

// Those whose light is one factor (their own pipeline: it is a short one, and
// its vertices bring the factor along).
struct TintedVertex {
    @builtin(position) pos: vec4<f32>,
    @location(0) @interpolate(flat) draw: u32,
    // Where it is on the layer, from -1 to 1.
    @location(1) place: vec2<f32>,
    // Rows of the factor (`gain_at`).
    @location(2) @interpolate(flat) a: vec4<f32>,
    @location(3) @interpolate(flat) b: vec4<f32>,
    @location(4) @interpolate(flat) c: vec4<f32>,
    // Of linear colors.
    @location(5) @interpolate(flat) linear: u32,
}

@vertex
fn vs_tinted(@builtin(vertex_index) vi: u32, @builtin(instance_index) ii: u32) -> TintedVertex {
    let d = draws[ii];
    let o = d.extra.w;
    let h = o + u32(lighting[o + 2u].w);
    var out: TintedVertex;
    out.pos = corner_place(d, vi);
    out.draw = ii;
    out.place = (corner(d, vi) - lighting[h].xy) * lighting[h].zw;
    out.a = lighting[h + 1u];
    out.b = lighting[h + 2u];
    out.c = lighting[h + 3u];
    out.linear = u32(lighting[o].w > 1.0);
    return out;
}

@fragment
fn fs_tinted(in: TintedVertex) -> @location(0) vec4<f32> {
    let d = draws[in.draw];
    let projective = (d.mode.y & FLAG_PROJECTIVE) != 0u;
    let px = layer_px(d, in.draw, in.pos.xy, d.inv_x, d.inv_y, d.inv_w, projective, d.src.zw, false, 0u);
    var src = px.src;
    var light = px.light;
    if src.a > 0.0 {
        light = tinted(src.rgb / src.a, gain_at(in.place, in.a, in.b, in.c), in.linear == 1u);
        if (d.mode.y & FLAG_CLAMP) != 0u { light = min(light, vec3<f32>(1.0)); }
        src = vec4<f32>(light * src.a, src.a);
    }
    return finish(d, in.pos.xy, src, light, px.k);
}

// Motion-blurred draws (their own pipeline, so the sample loop costs plain
// draws nothing): the equal-weight average of the layer at every sample
// placement, premultiplied, before opacity and matte (AE-CMP-064).
@fragment
fn fs_motion(in: VsOut) -> @location(0) vec4<f32> {
    let d = draws[in.draw];
    let p = in.pos.xy;
    var acc = vec4<f32>(0.0);
    var acc_light = vec3<f32>(0.0);
    let n = max(d.extra.z, 1u);
    let projective = (d.mode.y & FLAG_PROJECTIVE) != 0u;
    let lit = (d.mode.y & FLAG_LIT) != 0u;
    // Lit per sample: records of 7 + 5 per light + (8 + lights) per caster
    // + 1 + 64 per light (the shadow grid) vec4s.
    var stride = 0u;
    if lit && (d.mode.y & FLAG_LIT_SAMPLES) != 0u {
        let o = d.extra.w;
        let nl = u32(lighting[o + 3u].w);
        stride = 7u + 5u * nl + (9u + nl) * u32(lighting[o + 6u].y) + 1u + 64u * nl;
        if lighting[o].w > 0.0 { stride += ADVANCED_VEC4S; }
    }
    for (var i = 0u; i < n; i++) {
        let s = samples[d.extra.y + i];
        let px = layer_px(d, in.draw, p, s.inv_x, s.inv_y, s.inv_w, projective, s.inv_w.xy, lit, d.extra.w + i * stride);
        acc += px.src * px.k;
        acc_light += px.light * px.k;
    }
    return finish(d, p, acc / f32(n), acc_light / f32(n), 1.0);
}

// Opacity, track matte and blending of a layer pixel: `src` premultiplied,
// `light` the raw colour (Luminescent Premul), `k_in` its coverage.
fn finish(d: Draw, p: vec2<f32>, src_in: vec4<f32>, light: vec3<f32>, k_in: f32) -> vec4<f32> {
    let flags = d.mode.y;
    var src = src_in;
    var k = k_in;
    // Opacity (AE-CMP-031), then the track matte (AE-CMP-034).
    k = k * d.tgt.z;
    if (flags & FLAG_MATTE) != 0u {
        let mt = vec2<i32>(floor(p - d.matte.xy));
        var v = 0.0;
        if all(mt >= vec2<i32>(0)) && all(vec2<f32>(mt) < d.matte.zw) {
            let m = textureLoad(t_matte, mt, 0);
            // Luma of premultiplied colour = Luma(C) * a: transparent counts as black.
            v = select(m.a, luma(m.rgb), d.mode.z >= 3u);
        }
        if d.mode.z == 2u || d.mode.z == 4u {
            v = 1.0 - v;
        }
        k = k * clamp(v, 0.0, 1.0);
    }
    if (flags & FLAG_OCCLUDE) != 0u {
        var behind = false;
        let mt = vec2<i32>(floor(p - d.matte.xy));
        if all(mt >= vec2<i32>(0)) && all(vec2<f32>(mt) < d.matte.zw) {
            let m = textureLoad(t_matte, mt, 0);
            let kz = d.occl.x * p.x + d.occl.y * p.y + d.occl.z;
            var z = kz;
            if abs(d.occl.w) < 1.5 {
                z = select(-1.0, 1.0 / kz, kz > 0.0);
            }
            // MSAA averages the two depth halves with the zero clear.
            // Divide by geometric coverage, independently of material opacity.
            let model = (m.x + m.y) / max(m.w, 1e-6);
            behind = m.z > 0.0 && z > model * (1.0 + 1e-4) + 1e-3;
        }
        if behind != (d.occl.w < 0.0) { k = 0.0; }
    }
    src = src * k;
    if (flags & FLAG_DST) == 0u {
        return src;
    }
    return over_backdrop(d, p, src, light, k);
}

// `src` (premultiplied, coverage `k` applied) blended with what is below it.
fn over_backdrop(d: Draw, p: vec2<f32>, src_in: vec4<f32>, light: vec3<f32>, k: f32) -> vec4<f32> {
    var src = src_in;
    var backdrop = textureLoad(t_dst, vec2<i32>(floor(p)), 0);
    // Blend Colors Using 1.0 Gamma: blend in linear light. One call of the
    // blend below (it is inlined: a second call would double the shader).
    // (A pipeline of one mode blends the stored values.)
    let gamma = select(0.0, d.mask_val.z, MODE == ANY_MODE);
    var lit = light;
    if gamma != 0.0 {
        src = regamma(src, gamma);
        backdrop = regamma(backdrop, gamma);
        lit = regamma(vec4<f32>(light, 1.0), gamma).rgb;
    }
    let out = blend_px(d, p, src, backdrop, lit, k);
    if gamma == 0.0 {
        return out;
    }
    return regamma(out, 1.0 / gamma);
}

// Premultiplied colour with its straight colour raised to `e` (signed).
fn regamma(c: vec4<f32>, e: f32) -> vec4<f32> {
    if c.a <= 0.0 {
        return c;
    }
    let s = c.rgb / c.a;
    return vec4<f32>(sign(s) * pow(abs(s), vec3<f32>(e)) * c.a, c.a);
}

// `src` (premultiplied, coverage `k` applied) blended over the backdrop `b`.
fn blend_px(d: Draw, p: vec2<f32>, src_in: vec4<f32>, b: vec4<f32>, light: vec3<f32>, k: f32) -> vec4<f32> {
    let flags = d.mode.y;
    var src = src_in;
    // Generic blend (AE-CMP-012) / preserve underlying transparency (AE-CMP-032).
    let mode = select(MODE, d.mode.x, MODE == ANY_MODE);
    if mode >= MODE_STENCIL_ALPHA && mode <= MODE_SILHOUETTE_LUMA {
        let m = select(src.a, luma(src.rgb), mode == MODE_STENCIL_LUMA || mode == MODE_SILHOUETTE_LUMA);
        if mode >= MODE_SILHOUETTE_ALPHA { return b * (1.0 - saturate(m)); }
        // (Light above 1 makes what is there no more than opaque.)
        return b * clamp(m, 0.0, 1.0 / max(b.a, 1e-6));
    }
    if mode == MODE_DISSOLVE || mode == MODE_DANCING_DISSOLVE {
        let pixel = vec2<u32>(p + vec2<f32>(d.fwd_x.w, d.fwd_y.w));
        if noise(pixel, d.mode.w) >= src.a { return b; }
        src = vec4<f32>(src.rgb / src.a, 1.0);
    }
    let a_s = src.a;
    let a_b = b.a;
    let cs = src.rgb / select(1.0, a_s, a_s > 0.0);
    let cb = b.rgb / select(1.0, a_b, a_b > 0.0);
    let clamped = (flags & FLAG_CLAMP) != 0u;
    // Avoid integer re-quantization on uncovered pixels. Luminescent Premul
    // can intentionally carry light even in samples with zero intrinsic alpha.
    if mode != MODE_LUMINESCENT_PREMUL {
        if a_s == 0.0 { return b; }
        if a_b == 0.0 {
            return select(src, vec4<f32>(0), (flags & FLAG_PRESERVE) != 0u);
        }
    }
    if mode >= MODE_HUE && mode <= MODE_LUMINOSITY && (flags & FLAG_PRESERVE) == 0u {
        return component_mix(mode, cs, cb, a_s, a_b, d.tgt.w);
    }
    var bl = blend(mode, cb, cs, d.tgt.w);
    if clamped {
        bl = clamp(bl, vec3<f32>(0.0), vec3<f32>(1.0));
    }
    var co: vec3<f32>;
    var ao = a_s + a_b * (1.0 - a_s);
    switch mode {
        // The legacy operators act directly on premultiplied channels. Burn
        // is the complement of Dodge in the union-alpha output.
        case MODE_CLASSIC_COLOR_BURN: {
            let denominator = 1.0 - a_s + src.rgb;
            let none = denominator == vec3<f32>(0);
            let value = ao - (a_b - b.rgb) / select(denominator, vec3<f32>(1), none);
            co = select(value, vec3<f32>(0), none);
        }
        case MODE_ADD: { co = src.rgb + b.rgb; }
        case MODE_CLASSIC_COLOR_DODGE: {
            let denominator = 1.0 - src.rgb;
            let whole = (denominator == vec3<f32>(0)) | (b.rgb >= denominator);
            co = select(b.rgb / select(denominator, vec3<f32>(1), whole), vec3<f32>(1), whole);
        }
        case MODE_CLASSIC_DIFFERENCE: { co = abs(b.rgb - src.rgb); }
        case MODE_ALPHA_ADD: {
            ao = min(1.0, a_s + a_b);
            co = src.rgb + cb * (ao - a_s);
        }
        case MODE_LUMINESCENT_PREMUL: { co = light * k + b.rgb * (1.0 - a_s); }
        default: { co = (1.0 - a_b) * src.rgb + (1.0 - a_s) * b.rgb + a_s * a_b * bl; }
    }
    if (flags & FLAG_PRESERVE) != 0u {
        // Remove the source contribution outside the underlying coverage.
        if mode == MODE_ADD {
            co = a_s * a_b * bl + (1.0 - a_s) * b.rgb;
        } else {
            co -= (1.0 - a_b) * select(src.rgb, light * k, mode == MODE_LUMINESCENT_PREMUL);
        }
        ao = a_b;
    }
    if clamped {
        ao = clamp(ao, 0.0, 1.0);
        co = clamp(co, vec3<f32>(0.0), vec3<f32>(ao));
    }
    return vec4<f32>(co, ao);
}
