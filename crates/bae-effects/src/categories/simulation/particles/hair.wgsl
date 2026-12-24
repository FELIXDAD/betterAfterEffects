// CC Hair (AE 26.2.1): hairs that stand on the picture as on a surface, lean where the
// map falls and hang down by their weight. An instance is a hair, a strip along it.
struct Hair {
    // The part drawn, in pixels of the layer; the layer in its texture.
    view: vec4f,
    source: vec4f,
    size: vec2f,
    scale: f32,
    // How long and how wide to each side, in pixels of the layer.
    long: f32,
    wide: f32,
    // How far it bends, how far the map makes it lean.
    bend: f32,
    lean: f32,
    seed: u32,
    color: vec4f,
    light: vec3f,
    ambient: f32,
    diffuse: f32,
    shine: f32,
    sharp: f32,
    opacity: f32,
    // How much of its way is any way at all.
    noise: f32,
    // How many there are.
    count: f32,
}
@group(0) @binding(0) var<uniform> u: Hair;
@group(0) @binding(1) var src: texture_2d<f32>;
@group(0) @binding(2) var map: texture_2d<f32>;
struct Strand {
    @builtin(position) at: vec4f,
    @location(0) @interpolate(flat) color: vec4f,
    // Across it, from -1 to 1; past its two ends, in half widths; how light it is there.
    @location(1) across: vec4f,
}
const PARTS = 12u;
fn random3(id: u32) -> vec3f {
    var v = vec3u(id, id ^ 0x9e3779b9u, id ^ 0x85ebca6bu) ^ vec3u(u.seed);
    for (var i = 0; i < 2; i++) { v = (v ^ (v >> vec3u(16u))) * 0x7feb352du; }
    return vec3f(v >> vec3u(8u)) / 16777216.0;
}
fn height(q: vec2i) -> f32 {
    return textureLoad(map, clamp(q, vec2i(0), vec2i(textureDimensions(map)) - 1), 0).r;
}
@vertex
fn vertex(@builtin(vertex_index) corner: u32, @builtin(instance_index) id: u32) -> Strand {
    // From the top of the layer to its bottom: a lower one goes over those above.
    let anywhere = random3(id).xy;
    let root = vec2f(anywhere.x, (f32(id) + anywhere.y) / u.count) * u.size;
    let q = vec2i(floor(root * u.scale));
    let there = textureLoad(src, clamp(q + vec2i(u.source.xy), vec2i(0), vec2i(u.source.zw) - 1), 0);
    let fall = vec2f(height(q - vec2i(1, 0)), height(q - vec2i(0, 1))) - height(q);
    let stands = normalize(vec3f(fall * u.scale * u.lean, 1.0));
    let way = normalize(mix(stands, 2.0 * random3(id ^ 0x2545f491u) - 1.0, u.noise) + 0.000001);
    // It bends less and less towards its tip.
    let part = 1.0 / f32(PARTS);
    let mine = corner / 2u;
    var p = vec2f(0.0);
    var all = 0.0;
    var before = 0.0;
    var along = vec3f(0.0);
    for (var i = 0u; i < PARTS; i++) {
        let left = 1.0 - (f32(i) + 0.5) * part;
        let bent = normalize(way + vec3f(0.0, u.bend * (1.0 - left * left * left), 0.0));
        let step_ = bent.xy * u.long * part;
        if i < mine { p += step_; before += length(step_); }
        // Its way at a joint is between those of the two parts.
        if i + 1u == mine || i == mine { along += bent; }
        all += length(step_);
    }
    along = normalize(along);
    let flat_ = along.xy / max(length(along.xy), 0.00001);
    // Half as long again as half its width past each end, to fade.
    let past = 0.5 * u.wide * (f32(mine == PARTS) - f32(mine == 0u));
    let side = f32(corner & 1u) * 2.0 - 1.0;
    let seen = root + p + flat_ * past + side * u.wide * vec2f(-flat_.y, flat_.x);
    let ndc = (seen - u.view.xy) / u.view.zw * 2.0 - 1.0;
    // What it shines: the most where the light goes past the way the eye's own look is
    // thrown back from it, nothing where the light comes from behind its root.
    let back = 2.0 * along.z * along - vec3f(0.0, 0.0, 1.0);
    let lit = select(0.0, 1.0, dot(along, u.light) > -0.0001);
    let gloss = lit * pow(max(0.0, 1.0 - abs(dot(back, u.light))), u.sharp);
    // The rest of the light is that of where it stands.
    let even = u.ambient + u.diffuse * max(0.0, dot(way, u.light));
    let own = there.rgb / max(there.a, 0.00001);
    let color = vec4f(mix(u.color.rgb, own, u.color.a), there.a);
    let gone = there.a <= 0.0 || all <= 0.0;
    return Strand(
        vec4f(ndc.x, -ndc.y, 0.5, select(1.0, 0.0, gone)),
        color * vec4f(1.0, 1.0, 1.0, u.opacity * min(1.0, all * u.scale)),
        vec4f(side, vec2f(before + past, all - before - past) / u.wide, even + u.shine * gloss),
    );
}
@fragment
fn rim(b: Strand) -> @location(0) vec4f {
    let ends = saturate(0.5 + b.across.yz);
    let alpha = b.color.a * max(0.0, 1.0 - abs(b.across.x)) * ends.x * ends.y;
    if alpha <= 0.0 { discard; }
    // More light than all of its colour goes to white.
    let light = b.across.w;
    return vec4f(mix(b.color.rgb * min(light, 1.0), vec3f(1.0), saturate(light - 1.0)), 1.0) * alpha;
}
