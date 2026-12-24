// Shared by model shading and both shadow projections. Texture transforms
// belong to the slot, not the image, so packed maps can share storage.
struct MapUV {
    x: vec4<f32>, // transform row, UV set
    y: vec4<f32>, // transform row, texture present
}
struct Material {
    base: vec4<f32>,
    pbr: vec4<f32>, // metallic, roughness, normal scale, AO strength
    emissive: vec4<f32>, // linear emission including strength, IOR
    surface: vec4<f32>, // cutoff (-1 opaque, -2 blend), transmission, double sided, vertex colours in sRGB
    maps: array<MapUV, 6>,
}
@group(1) @binding(0) var<uniform> m: Material;
@group(1) @binding(1) var s_mat: sampler;
@group(1) @binding(2) var t_base: texture_2d<f32>;
@group(1) @binding(3) var t_mr: texture_2d<f32>;
@group(1) @binding(4) var t_normal: texture_2d<f32>;
@group(1) @binding(5) var t_emission: texture_2d<f32>;
@group(1) @binding(6) var t_ao: texture_2d<f32>;
@group(1) @binding(7) var t_transmission: texture_2d<f32>;

fn coord(slot: u32, uv: vec4<f32>) -> vec2<f32> {
    let t = m.maps[slot];
    let p = vec3<f32>(select(uv.xy, uv.zw, t.x.w > 0.5), 1.0);
    return vec2<f32>(dot(t.x.xyz,p),dot(t.y.xyz,p));
}

fn from_srgb(color: vec4<f32>) -> vec4<f32> {
    let c = max(color.rgb, vec3<f32>(0.0));
    let curved = pow((c + 0.055) / 1.055, vec3<f32>(2.4));
    return vec4<f32>(select(curved, c / 12.92, c <= vec3<f32>(0.04045)), color.a);
}

// After Effects 26.2.1 blends the texels, and an FBX's vertex colours, as they
// look and makes the result linear.
fn albedo(uv: vec4<f32>, color: vec4<f32>) -> vec4<f32> {
    var base = m.base;
    if m.surface.w > 0.5 {
        base *= from_srgb(color);
    } else {
        base *= color;
    }
    if m.maps[0].y.w > 0.5 {
        base *= from_srgb(textureSample(t_base, s_mat, coord(0u,uv)));
    }
    return base;
}

fn metal_rough(uv: vec4<f32>) -> vec2<f32> {
    var mr = m.pbr.xy;
    if m.maps[1].y.w > 0.5 {
        mr *= textureSample(t_mr, s_mat, coord(1u,uv)).bg;
    }
    return mr;
}

fn coverage(uv: vec4<f32>, alpha: f32, metallic: f32) -> f32 {
    var a = 1.0;
    if m.surface.x < -1.5 {
        a = alpha;
    } else if m.surface.x >= 0.0 {
        a = select(1.0, 0.0, alpha < m.surface.x);
    }
    // Thin straight-through approximation, no refraction. Metallic areas
    // cannot transmit. Retain the normal-incidence dielectric reflection.
    if m.surface.y > 0.0 {
        let transmit = m.surface.y * textureSample(t_transmission, s_mat, coord(5u,uv)).r;
        let f0 = (m.emissive.w - 1.0) / (m.emissive.w + 1.0);
        a *= 1.0 - transmit * (1.0 - metallic) * (1.0 - f0 * f0);
    }
    return clamp(a, 0.0, 1.0);
}
