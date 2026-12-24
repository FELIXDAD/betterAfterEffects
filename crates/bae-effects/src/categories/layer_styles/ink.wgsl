// One step of a layer's styles, and what it draws on a pixel.
const NO_RAMP=4u;
struct Op {
    kind: u32,
    mode: u32,
    soft: u32,
    ramp: u32,
    color: vec4f,
    shadow: vec4f,
    geometry: vec4f,
    light: vec4f,
    options: vec4f,
    paint: vec4f,
}
// Straight colour and coverage, and the mode it blends in.
struct Ink { color: vec3f, alpha: f32, mode: u32 }

// A texel's place in an image, exact in half precision however large that is.
fn as_corner(p: vec2f) -> vec4f { let high=floor(p/64.); return vec4f(p-high*64.,high); }
fn corner(c: vec4f) -> vec2f { return c.xy+c.zw*64.; }
