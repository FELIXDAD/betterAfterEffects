// One step of a layer's styles, and what it draws on a pixel.
const NO_RAMP=3u;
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
