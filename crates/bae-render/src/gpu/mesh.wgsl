// 3D model layers (graph::MeshNode): triangles through the comp's camera with
// a depth buffer (reversed: 1 near, 0 far), shaded with the metallic-roughness
// model (GGX) under the comp's lights. Lights follow the Classic 3D records of
// light.rs (kind, falloff, cone); a diffuse of 100 % matches Lambert. An
// environment light with a picture (exec/env.rs) adds image-based light:
// diffuse from its irradiance map, reflections from its mip chain (rougher
// surfaces read smaller levels). Without lights the model stands in a studio
// (`studio`), as in After Effects.

struct Light {
    // Position (comp space) and kind (0 ambient, 1 parallel, 2 point, 3 spot).
    p: vec4<f32>,
    // Direction the light points and falloff (0 none, 1 smooth, 2 inverse square).
    d: vec4<f32>,
    // Colour × intensity and radius.
    c: vec4<f32>,
    // cos outer, cos inner, falloff distance.
    k: vec4<f32>,
    // Comp space → the light's shadow map clip space.
    shadow: mat4x4<f32>,
    // Shadow map layer (−1: none), shadow darkness, depth bias, texel size.
    s: vec4<f32>,
}

struct Frame {
    // Camera space → clip space of the target.
    clip: mat4x4<f32>,
    // Comp space → camera space.
    view: mat4x4<f32>,
    // Model space → comp space, and its normal matrix.
    model: mat4x4<f32>,
    normal: mat4x4<f32>,
    // Eye (comp space) and light count.
    eye: vec4<f32>,
    // x: display-encode the shading (a non-linear working space), y: opacity.
    out: vec4<f32>, // z: metal scale, w: placement parity
    layer: vec4<f32>, // ambient (-1: unlit), diffuse, specular, roughness scale
    // Comp directions → environment picture directions.
    env_rot: mat4x4<f32>,
    // Environment light colour × intensity and its level count (0: none).
    env: vec4<f32>,
    lights: array<Light, 8>,
}

@group(0) @binding(0) var<uniform> f: Frame;
@group(2) @binding(0) var t_env: texture_2d<f32>;
@group(2) @binding(1) var t_irr: texture_2d<f32>;
@group(2) @binding(2) var s_env: sampler;
// Light-view depth of the models that cast shadows (one layer per light).
@group(2) @binding(3) var t_shadow: texture_depth_2d_array;
@group(2) @binding(4) var s_shadow: sampler_comparison;

struct VsIn {
    @location(0) pos: vec3<f32>,
    @location(1) normal: vec3<f32>,
    @location(2) uv: vec2<f32>,
    @location(3) uv1: vec2<f32>,
    @location(4) tangent: vec4<f32>,
    @location(5) color: vec4<f32>,
}

// Shaded once per pixel, inside the triangle also where that covers only part
// of the pixel; the four samples are for the outline. What is finer than a
// pixel on the surface itself is averaged by the textures' smaller levels and
// by `highlight_width`.
struct VsOut {
    @builtin(position) clip: vec4<f32>,
    @interpolate(perspective, centroid) @location(0) world: vec3<f32>,
    @interpolate(perspective, centroid) @location(1) normal: vec3<f32>,
    @interpolate(perspective, centroid) @location(2) uv: vec4<f32>,
    @interpolate(perspective, centroid) @location(4) tangent: vec4<f32>,
    @interpolate(perspective, centroid) @location(5) color: vec4<f32>,
    // Camera depth.
    @interpolate(perspective, centroid) @location(3) depth: f32,
}

// Samples per pixel of the target.
override SAMPLES: u32 = 1u;

struct FsOut {
    @location(0) color: vec4<f32>,
    // Camera depth as two halves (hi + lo: a half-float texture keeps it
    // to ~1e-3 px), alpha and the fraction of covered samples. Clear
    // samples contribute zero to all four channels.
    @location(1) depth: vec4<f32>,
    // The samples a cut-out texture leaves.
    @builtin(sample_mask) samples: u32,
}

@vertex
fn vs_mesh(v: VsIn) -> VsOut {
    let world = f.model * vec4<f32>(v.pos, 1.0);
    var o: VsOut;
    let camera = f.view * world;
    o.clip = f.clip * camera;
    o.depth = camera.z;
    o.world = world.xyz;
    o.normal = (f.normal * vec4<f32>(v.normal, 0.0)).xyz;
    o.uv = vec4<f32>(v.uv,v.uv1);
    o.tangent = vec4<f32>((f.model * vec4<f32>(v.tangent.xyz,0.0)).xyz,v.tangent.w * f.out.w);
    o.color = v.color;
    return o;
}

fn to_display(c: vec3<f32>) -> vec3<f32> {
    let x = max(c, vec3<f32>(0.0));
    return select(1.055 * pow(x, vec3<f32>(1.0 / 2.4)) - 0.055, x * 12.92, x <= vec3<f32>(0.0031308));
}

fn smooth01(e0: f32, e1: f32, x: f32) -> f32 {
    if e0 == e1 { return select(0.0, 1.0, x >= e0); }
    let t = clamp((x - e0) / (e1 - e0), 0.0, 1.0);
    return t * t * (3.0 - 2.0 * t);
}

const PI: f32 = 3.14159265;

// How much of a light reaches `world` past the models casting shadows
// (3×3 percentage-closer filtering of its shadow map).
fn shadowed(l: Light, world: vec3<f32>) -> f32 {
    let c = l.shadow * vec4<f32>(world, 1.0);
    if c.w <= 0.0 { return 1.0; }
    let ndc = c.xyz / c.w;
    let uv = vec2<f32>(0.5 + 0.5 * ndc.x, 0.5 - 0.5 * ndc.y);
    if any(uv < vec2<f32>(0.0)) || any(uv > vec2<f32>(1.0)) || ndc.z > 1.0 { return 1.0; }
    let layer = i32(l.s.x);
    var lit = 0.0;
    for (var y = -1; y <= 1; y++) {
        for (var x = -1; x <= 1; x++) {
            let at = uv + vec2<f32>(f32(x), f32(y)) * l.s.w;
            lit += textureSampleCompareLevel(t_shadow, s_shadow, at, layer, ndc.z - l.s.z);
        }
    }
    return lit / 9.0;
}

// Equirectangular uv of a direction (see env.wgsl).
fn equirect(d: vec3<f32>) -> vec2<f32> {
    let n = normalize(d);
    return vec2<f32>(0.5 + atan2(n.x, n.z) / (2.0 * PI), 0.5 + asin(clamp(n.y, -1.0, 1.0)) / PI);
}

// Split-sum environment BRDF, analytic fit (Karis 2014): the share of the
// reflected picture that leaves toward the eye.
fn env_brdf(f0: vec3<f32>, rough: f32, nv: f32) -> vec3<f32> {
    let r = rough * vec4<f32>(-1.0, -0.0275, -0.572, 0.022) + vec4<f32>(1.0, 0.0425, 1.04, -0.04);
    let a004 = min(r.x * r.x, exp2(-9.28 * nv)) * r.x + r.y;
    let ab = vec2<f32>(-1.04, 1.04) * a004 + r.zw;
    return f0 * ab.x + ab.y;
}

// The linear light a surface gets from a lamp. After Effects multiplies the
// lamp's color and strength, its falloff and the angle as display values: a
// lamp of 50 % gives a fifth of the light. (Its curve is this approximation of
// sRGB's.) A highlight is as bright as the numbers say.
fn lamp(x: vec3<f32>) -> vec3<f32> {
    return x * (x * (x * 0.305306011 + 0.682171111) + 0.012522878);
}

// What After Effects 26.2.1 lights models with in a comp without lights: a
// hidden environment light, fixed in the comp. Fitted to its pictures of
// spheres of 12 materials from seven sides: six soft lights (spherical
// Gaussians) and light from everywhere. The mean difference is one 8-bit level
// on matt surfaces, two to four on glossy ones; mirrors show soft lights
// instead of its picture. In threes, a light to a column: `dir` is where they
// are (comp space: right, down, away), `sharp` how narrow, `strength` how
// strong; the rest is what a Lambertian surface makes of them (Hill's fit).
struct Studio {
    dir: mat3x3<f32>,
    sharp: vec3<f32>,
    strength: vec3<f32>,
    round: vec3<f32>,
    round_scale: vec3<f32>,
    matte: vec3<f32>,
}
const STUDIO_FRONT = Studio(
    mat3x3<f32>(0.41655, -0.61885, -0.66597, 0.37253, -0.615, -0.69498, -0.30482, -0.18349, 0.93457),
    vec3<f32>(80.0, 7.075, 42.951), vec3<f32>(54.834, 0.934, 1.4248), vec3<f32>(0.077641, 0.261073, 0.105962),
    vec3<f32>(8.9443, 2.66, 6.5537), vec3<f32>(1.353708, 0.226695, 0.064801));
const STUDIO_BACK = Studio(
    mat3x3<f32>(-0.77517, -0.57282, -0.26644, 0.51671, -0.15446, 0.84211, 0.45829, 0.59723, -0.65825),
    vec3<f32>(80.0, 9.82, 11.434), vec3<f32>(1.182, 0.5122, 0.1444), vec3<f32>(0.077641, 0.221606, 0.20537),
    vec3<f32>(8.9443, 3.1337, 3.3814), vec3<f32>(0.029181, 0.09369, 0.023049));
const STUDIO_EVERYWHERE: f32 = 0.0254;
const STUDIO_COLOR: vec3<f32> = vec3<f32>(1.048, 1.0, 0.956);

// Three of them on a matt surface facing `n`, and around the mirrored
// direction `r` seen through a lobe as sharp as `sharp`.
fn studio(l: Studio, n: vec3<f32>, r: vec3<f32>, sharp: f32) -> vec2<f32> {
    let facing = n * l.dir;
    let near = 0.36 * facing + l.round;
    let shade = select(saturate(facing), near * near * l.round_scale, abs(0.36 * facing) <= l.round);
    // `along`, how long both lobes' sum is, against their lengths' sum.
    let both = l.sharp + sharp;
    let away = 2.0 * sharp * l.sharp * (1.0 - r * l.dir);
    let along = sqrt(max(both * both - away, vec3<f32>(1e-6)));
    let seen = l.strength / along * exp(-away / (both + along));
    return vec2<f32>(dot(shade, l.matte), dot(seen, vec3<f32>(sharp)));
}

// The squared GGX width of a light's highlight, widened by how much the surface
// turns within the pixel (after Tokuyoshi and Kaplanyan 2019): one thinner
// than a pixel keeps its light instead of breaking up.
fn highlight_width(rough: f32, normal: vec3<f32>) -> f32 {
    let n = normalize(normal);
    let dx = dpdx(n);
    let dy = dpdy(n);
    // The variance of a step as wide as the pixel is a twelfth of its square,
    // GGX's is half its squared width, and the two axes are averaged.
    let turn = min((dot(dx, dx) + dot(dy, dy)) / 12.0, 0.18);
    return min(rough * rough * rough * rough + turn, 1.0);
}

@fragment
fn fs_mesh(i: VsOut, @builtin(front_facing) front: bool) -> FsOut {
    let facing = front == (f.out.w > 0.0);
    let base = albedo(i.uv, i.color);
    let mr = metal_rough(i.uv);
    let metallic = clamp(mr.x * f.out.z, 0.0, 1.0);
    let rough = clamp(mr.y * f.layer.w, 0.04, 1.0);
    var samples = 15u;
    var alpha = base.a;
    if m.surface.x >= 0.0 && SAMPLES == 4u {
        // The cut's edge through the pixel, from how fast alpha changes.
        let part = clamp((alpha - m.surface.x) / max(fwidth(alpha), 1e-4) + 0.5, 0.0, 1.0);
        var some = array<u32, 5>(0u, 1u, 9u, 11u, 15u);
        samples = some[u32(round(part * 4.0))];
        alpha = select(0.0, 1.0, samples != 0u);
    }
    let a = coverage(i.uv, alpha, metallic) * f.out.y;
    var n = normalize(i.normal);
    if m.maps[2].y.w > 0.5 {
        let map = 2.0 * textureSample(t_normal, s_mat, coord(2u,i.uv)).xyz - 1.0;
        let tangent = i.tangent.xyz - n * dot(n,i.tangent.xyz);
        if dot(tangent,tangent) > 1e-10 {
            let t = normalize(tangent);
            let b = cross(n,t) * i.tangent.w;
            n = normalize((t * map.x + b * map.y) * m.pbr.z + n * map.z);
        }
    }
    if !facing { n = -n; }
    var emission = m.emissive.rgb;
    if m.maps[3].y.w > 0.5 {
        emission *= textureSample(t_emission, s_mat, coord(3u,i.uv)).rgb;
    }
    var ao = 1.0;
    if m.maps[4].y.w > 0.5 {
        ao = mix(1.0,textureSample(t_ao, s_mat, coord(4u,i.uv)).r,m.pbr.w);
    }
    let a2 = highlight_width(rough, i.normal);
    if a <= 0.0 || (!facing && m.surface.z < 0.5) { discard; }
    let v = normalize(f.eye.xyz - i.world);
    let dielectric = (m.emissive.w - 1.0) / (m.emissive.w + 1.0);
    let f0 = mix(vec3<f32>(dielectric * dielectric), base.rgb, metallic);
    let nv = max(dot(n, v), 1e-4);
    // After Effects 26.2.1's material, from its pictures of spheres of 14
    // materials under a lamp (mean difference below half an 8-bit level). What
    // is not a metal mirrors less the rougher it is; of what a surface mirrors,
    // the square of the roughness goes everywhere, as from a matt one.
    let rough2 = rough * rough;
    let shiny = mix(vec3<f32>(dielectric * dielectric / (1.0 + 3.0 * rough2 * rough2)), base.rgb, metallic);
    let grazing = (1.0 - rough2) * (1.0 - min(nv, 1.0));
    let grazing2 = grazing * grazing;
    let mirror = shiny + (1.0 - shiny) * (grazing2 * grazing2 * grazing);
    var color = emission;
    let count = u32(f.eye.w);
    let levels = f.env.w;
    if f.layer.x < 0.0 {
        color += base.rgb;
    } else if count == 0u && levels == 0.0 {
        let sharp = 0.361 / a2 + 2.51;
        let r = reflect(-v, n);
        let light = studio(STUDIO_FRONT, n, r, sharp) + studio(STUDIO_BACK, n, r, sharp);
        let matte = light.x * STUDIO_COLOR + STUDIO_EVERYWHERE;
        let mirrored = mix(light.y * STUDIO_COLOR + STUDIO_EVERYWHERE, matte, rough2);
        color += ((1.0 - mirror) * (1.0 - metallic) * base.rgb * matte * f.layer.y + mirror * mirrored * f.layer.z) * ao * f.layer.x;
    }
    if levels > 0.0 && f.layer.x >= 0.0 {
        let irr = textureSampleLevel(t_irr, s_env, equirect((f.env_rot * vec4<f32>(n, 0.0)).xyz), 0.0).rgb;
        let r = reflect(-v, n);
        // The GGX lobe's width in level-0 texels picks the level.
        let width = f32(textureDimensions(t_env).x);
        let lod = clamp(log2(max(rough * rough * width / PI, 1.0)), 0.0, levels - 1.0);
        let pre = textureSampleLevel(t_env, s_env, equirect((f.env_rot * vec4<f32>(r, 0.0)).xyz), lod).rgb;
        let fe = env_brdf(f0, rough, nv);
        color += ((1.0 - fe) * (1.0 - metallic) * base.rgb * irr * f.layer.y + fe * pre * f.layer.z) * f.env.rgb * ao * f.layer.x;
    }
    for (var li = 0u; li < count && f.layer.x >= 0.0; li++) {
        let l = f.lights[li];
        let kind = u32(l.p.w);
        if kind == 0u {
            color += base.rgb * lamp(l.c.rgb) * ao * f.layer.x;
            continue;
        }
        var to_light: vec3<f32>;
        var dist: f32;
        if kind == 1u {
            to_light = -l.d.xyz;
            dist = dot(i.world - l.p.xyz, l.d.xyz);
        } else {
            let t = l.p.xyz - i.world;
            dist = length(t);
            to_light = t / max(dist, 1e-6);
        }
        let nl = dot(n, to_light);
        if nl <= 0.0 { continue; }
        var atten = 1.0;
        let falloff = u32(l.d.w);
        if falloff == 1u {
            atten = 1.0 - smooth01(l.c.w, l.c.w + l.k.z, dist);
        } else if falloff == 2u && dist > l.c.w {
            atten = (l.c.w / dist) * (l.c.w / dist);
        }
        if kind == 3u {
            atten *= smooth01(l.k.x, l.k.y, dot(l.d.xyz, -to_light));
        }
        if l.s.x >= 0.0 {
            atten *= 1.0 - l.s.y * (1.0 - shadowed(l, i.world));
        }
        let h = normalize(to_light + v);
        let nh = max(dot(n, h), 0.0);
        let dd = nh * nh * (a2 - 1.0) + 1.0;
        let highlight = a2 / (PI * dd * dd);
        let light = l.c.rgb * (atten * nl);
        let matte = lamp(light);
        let mirrored = mix(light * highlight, matte, rough2);
        color += (1.0 - mirror) * (1.0 - metallic) * base.rgb * matte * f.layer.y + mirror * mirrored * f.layer.z;
    }
    if f.out.x > 0.5 {
        color = to_display(color);
    }
    var o: FsOut;
    o.color = vec4<f32>(color * a, a);
    o.samples = samples;
    let hi = unpack2x16float(pack2x16float(vec2<f32>(i.depth, 0.0))).x;
    o.depth = vec4<f32>(hi, i.depth - hi, a, 1.0);
    return o;
}
