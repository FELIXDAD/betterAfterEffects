// Instance attributes: center/first edge, second edge/texture center,
// texture half-extent/shape/texture selector, straight RGBA.
struct Sprite {
    x: vec4f, y: vec4f, brush: vec4f, color: vec4f
}

@group(0) @binding(3) var<storage, read_write> sprites: array<Sprite>;
const LINE = 1.;
const STAR = 2.;
const SPHERE = 3.;
const SOFT = 4.;
const BUBBLE = 5.;
const TILE = 6.;
const TRIANGLE = 7.;
const FLAKE = 8.;
const DISC = 9.;
const WIRE = 10.;
fn sprite(pos: vec2f, half: vec2f, angle: f32, style: f32, color: vec4f) -> Sprite {
    return Sprite(vec4f(pos, rot(vec2f(half.x, 0.), angle)), vec4f(rot(vec2f(0., half.y), angle), 0., 0.), vec4f(0., 0., style, 0.), color);
}
