// So much of the one picture, so much of the other, and the rest a colour. Both are as large as
// the frame and transparent where they are not; places are pixels of the frame.

struct Mix {
    // x0, y0, width, height.
    dst: vec4<i32>,
    goes: vec4<i32>,
    comes: vec4<i32>,
    // Where the first pixel of each is in its texture.
    origins: vec4<u32>,
    // Their alpha: 0 premultiplied, 1 straight, 2 opaque (xy); how the result is written
    // (`Store`, z); what is mixed (w).
    modes: vec4<u32>,
    // How much of the one and of the other (xy).
    parts: vec4<f32>,
    // How much of it there is in w. (Light, where that is mixed.)
    color: vec4<f32>,
    // Where: where the one is and the other, so much of either (xy), and everywhere (z).
    // Whether it is that of a picture (w).
    there: vec4<f32>,
}

@group(0) @binding(0) var<uniform> u: Mix;
@group(0) @binding(1) var tex_goes: texture_2d<f32>;
@group(0) @binding(2) var tex_comes: texture_2d<f32>;
@group(0) @binding(3) var out: texture_storage_2d<WORKING_FORMAT, write>;
// One pixel: the colour, where it is taken from a picture. In light.
@group(0) @binding(4) var tex_color: texture_2d<f32>;

// What is mixed: the numbers of the pictures, or the light of them.
const LIGHT: u32 = 1u;
// Two that lie over each other, each as much of it as there is.
const OVER: u32 = 2u;
// Two that are added, and what they leave free too.
const ADDED: u32 = 3u;
// The one or the other, whichever is lighter.
const LIGHTER: u32 = 4u;
// The light of pictures that are light already.
const LIT: u32 = 5u;
const VIDEO: f32 = 2.4;

// Premultiplied, of light where that is mixed.
fn taken(c: vec4<f32>, mode: u32) -> vec4<f32> {
    let a = select(c.a, 1.0, mode == 2u);
    if u.modes.w != LIGHT {
        return vec4(select(c.rgb, c.rgb * a, mode == 1u), a);
    }
    if a <= 0.0 { return vec4(0.0); }
    let straight = select(c.rgb, c.rgb / a, mode == 0u);
    return vec4(pow(max(straight, vec3(0.0)), vec3(VIDEO)) * a, a);
}

fn goes(p: vec2<i32>) -> vec4<f32> {
    let q = p - u.goes.xy;
    if any(q < vec2(0)) || any(q >= u.goes.zw) { return vec4(0.0); }
    return taken(textureLoad(tex_goes, vec2<u32>(q) + u.origins.xy, 0), u.modes.x);
}

fn comes(p: vec2<i32>) -> vec4<f32> {
    let q = p - u.comes.xy;
    if any(q < vec2(0)) || any(q >= u.comes.zw) { return vec4(0.0); }
    return taken(textureLoad(tex_comes, vec2<u32>(q) + u.origins.zw, 0), u.modes.y);
}

@compute @workgroup_size(8, 8)
fn main(@builtin(global_invocation_id) id: vec3<u32>) {
    if any(vec2<i32>(id.xy) >= u.dst.zw) { return; }
    let p = vec2<i32>(id.xy) + u.dst.xy;
    let a = goes(p);
    let b = comes(p);
    var color = u.color.rgb;
    if u.there.w > 0.0 { color = textureLoad(tex_color, vec2(0), 0).rgb; }
    var c = u.parts.x * a + u.parts.y * b + vec4(color, 1.0) * u.color.w * dot(u.there.xyz, vec3(a.a, b.a, 1.0));
    if (u.modes.w == LIGHT || u.modes.w == LIT) && c.a > 0.0 {
        c = vec4(pow(c.rgb / c.a, vec3(1.0 / VIDEO)) * c.a, c.a);
    } else if u.modes.w == OVER {
        c.a = 1.0 - (1.0 - u.parts.x * a.a) * (1.0 - u.parts.y * b.a);
    } else if u.modes.w == LIGHTER {
        let luma = vec3(0.299, 0.587, 0.114);
        c = select(b, a, b.a <= 0.0 || (a.a > 0.0 && dot(a.rgb, luma) >= dot(b.rgb, luma)));
    } else if u.modes.w == ADDED {
        let free = u.parts.x * (1.0 - a.a) + u.parts.y * (1.0 - b.a);
        let sum = u.parts.x * a.rgb / max(a.a, 1e-6) + u.parts.y * b.rgb / max(b.a, 1e-6);
        c = vec4(sum, 1.0) * (1.0 - min(free, 1.0));
    }
    textureStore(out, id.xy, fx_stored(c, u.modes.z));
}
