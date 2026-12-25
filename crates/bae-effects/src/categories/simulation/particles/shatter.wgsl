// Shatter (AE 26.2.1): the layer in thick pieces that two forces blow off. `place` works
// out where every piece is; `vertex` with `nearest` and `behind` draws them, one layer of
// them after another where something can be seen through; `wire` draws their edges.
struct Shatter {
    // The part drawn, in pixels of the layer from its middle.
    view: vec4f,
    // From a point in space, from the layer's middle, z going away, to where it is seen
    // from there, times how far away it is.
    seen_x: vec4f,
    seen_y: vec4f,
    far: vec4f,
    // Where it is seen from; 1: all of it, 2: what is still whole, 3: only the pieces.
    eye: vec4f,
    // Where the light is, 1 if it shines the same way everywhere; its colour and what is
    // light everywhere.
    light: vec4f,
    light_color: vec4f,
    // How much is scattered, mirrored, how sharply; pixels drawn to one of the layer.
    material: vec4f,
    // The layer and how thick it is; how far a piece may go astray.
    size: vec4f,
    // The colour and how opaque.
    color: vec4f,
    // What the front, the sides and the back show; how many steps there are.
    modes: vec4u,
    // About X and Y; 1: as the gradient's light, -1: as its shade; how many pieces.
    turning: vec4f,
    // Pictures of the front, the sides and the back: where the layer is in each, and how
    // large it is there; then how large each is, and the gradient.
    places: array<vec4f, 3>,
    sizes: array<vec4f, 2>,
    // How far the picture is moved, in its pixels, and the part of a clip space that is.
    aside: vec4f,
    // The forces, for the view that shows them.
    forces: array<vec4f, 2>,
}
// A thirtieth of a second.
struct Step {
    // Where each force is, from the layer's middle, and how far it reaches: at its
    // beginning, and at its end.
    before: array<vec4f, 2>,
    forces: array<vec4f, 2>,
    // How fast each pushes; how fast that turns a piece; how much weight counts.
    push: vec4f,
    // How a piece falls, and how much of its speed it loses.
    pull: vec4f,
    // How long the step is; how much light in the gradient is enough; how much a lopsided
    // piece wobbles; whether there is a force in it, 2: in none after it.
    more: vec4f,
}
struct Piece {
    // Its middle, from the layer's.
    middle: vec2f,
    // Where its corners are from.
    at: vec2f,
    // How lopsided it is: what is on its diagonal, and how much taller than wide, of what
    // it takes to turn it.
    lopsided: vec2f,
    // How much lighter than the average it is.
    lighter: f32,
    first: u32,
    count: u32,
    // 1: it stays where it is.
    fixed: u32,
}
struct Place {
    // How far it has gone, 1: it has come off.
    moved: vec4f,
    // How it is turned, a quaternion.
    turned: vec4f,
}
@group(0) @binding(0) var<uniform> u: Shatter;
@group(0) @binding(1) var<storage, read> pieces: array<Piece>;
@group(0) @binding(2) var<storage, read> corners: array<vec2f>;
@group(0) @binding(3) var<storage, read> steps: array<Step>;
@group(0) @binding(4) var gradient: texture_2d<f32>;
@group(0) @binding(5) var<storage, read_write> placed: array<Place>;

@group(0) @binding(6) var<storage, read> places: array<Place>;
@group(0) @binding(7) var front_image: texture_2d<f32>;
@group(0) @binding(8) var side_image: texture_2d<f32>;
@group(0) @binding(9) var back_image: texture_2d<f32>;
@group(1) @binding(0) var before: texture_depth_multisampled_2d;

// ---- where the pieces are ----

const STEP = 1.0 / 30.0;

fn chance(seed: u32) -> vec4f {
    var v = vec4u(seed, seed ^ 0x9e3779b9u, seed * 0x85ebca6bu, seed + 0xc2b2ae35u);
    v = v * 1664525u + 1013904223u;
    v += v.yzxy * v.wxyz;
    v ^= v >> vec4u(16u);
    v += v.yzxy * v.wxyz;
    v ^= v >> vec4u(16u);
    return vec4f(v >> vec4u(8u)) / 16777216.0;
}
// From a force to the nearest corner of a piece that has moved, of its front or back.
fn nearest_corner(piece: Piece, moved: vec3f, force: vec3f) -> f32 {
    var least = 1e30;
    for (var i = 0u; i < piece.count; i++) {
        let to = corners[piece.first + i] + piece.at + moved.xy - force.xy;
        least = min(least, dot(to, to));
    }
    let deep = min(abs(moved.z - force.z), abs(moved.z + u.size.z - force.z));
    return sqrt(least + deep * deep);
}
// One turn after another.
fn then(a: vec4f, b: vec4f) -> vec4f {
    return vec4f(b.w * a.xyz + a.w * b.xyz + cross(b.xyz, a.xyz), a.w * b.w - dot(a.xyz, b.xyz));
}
@compute @workgroup_size(64)
fn place(@builtin(global_invocation_id) id: vec3u, @builtin(num_workgroups) groups: vec3u) {
    let n = id.x + id.y * groups.x * 64u;
    if n >= u32(u.turning.w) { return; }
    let piece = pieces[n];
    if piece.fixed == 1u {
        placed[n] = Place(vec4f(0.0), vec4f(0.0, 0.0, 0.0, 1.0));
        return;
    }
    var light = 1.0;
    if u.turning.z != 0.0 {
        let size = u.sizes[1].zw;
        let q = clamp(vec2i(floor((piece.middle / u.size.xy + 0.5) * size)), vec2i(0), vec2i(size) - 1);
        light = dot(textureLoad(gradient, q, 0).rgb, vec3f(1.0 / 3.0));
        if u.turning.z < 0.0 { light = 1.0 - light; }
    }
    var off = false;
    var moved = vec3f(0.0);
    var speed = vec3f(0.0);
    var turned = vec4f(0.0, 0.0, 0.0, 1.0);
    var spin = vec3f(0.0);
    // Of each force: whether it has had the piece; whether it was let, a step ago, and how
    // far before the piece it ended then.
    var had = array<bool, 2>();
    var known = array<bool, 2>();
    var gap = array<f32, 2>();
    for (var k = 0u; k < u.modes.w; k++) {
        let step = steps[k];
        let long = step.more.x;
        // The lighter, the faster it goes, and the sooner it slows down.
        let ease = exp(step.push.w * piece.lighter);
        // When each gets there within the step: from where it is on in the first one.
        var when = array<f32, 2>(1.0, 1.0);
        for (var f = 0u; f < 2u; f++) {
            if step.more.w == 0.0 || had[f] { continue; }
            if step.more.y + light <= 1.0 {
                known[f] = false;
                continue;
            }
            let reach = step.forces[f].w;
            let beyond = nearest_corner(piece, moved, step.forces[f].xyz) - reach;
            if beyond > 0.0 || reach <= 0.0 {
                gap[f] = beyond;
                known[f] = true;
            } else {
                when[f] = STEP * select((beyond + reach) / reach, gap[f] / (gap[f] - beyond), known[f]);
            }
        }
        // The first one to get there, then the other: the piece is on its way by then.
        var now = false;
        var late = STEP;
        var push = vec3f(0.0);
        var further = vec3f(0.0);
        var spun = vec2f(0.0);
        for (var i = 0u; i < 2u; i++) {
            let f = select(0u, 1u, (when[1] < when[0]) == (i == 0u));
            if when[f] > long { continue; }
            // (AE has a piece that is on its way already where it is at the end of the step,
            // and the force where it is by now.)
            let here = moved + speed * long + further;
            let force = mix(step.before[f], step.forces[f], when[f] / STEP);
            if now && !known[f] {
                let near = nearest_corner(piece, here, force.xyz);
                when[f] = clamp(STEP * near / step.forces[f].w, 0.0, long);
            }
            had[f] = true;
            let from_it = vec3f(piece.middle, 0.5 * u.size.z) + here - force.xyz;
            let way = from_it / max(length(from_it), 1e-6);
            let astray = u.size.w;
            let any = (2.0 * chance(2u * n + f) - 1.0) * 1.7320508;
            let fast = step.push[f] * ease;
            let goes = fast * (way + astray * any.xyz);
            push += goes;
            further += goes * (long - when[f]);
            late = min(late, when[f]);
            now = true;
            let across = length(way.xy);
            if across > 1e-5 {
                let turns = fast * step.push.z * (1.0 + astray * any.w);
                spun += turns * vec2f(way.y, -way.x) / across;
            }
        }
        if !off && !now {
            if step.more.w == 2.0 { break; }
            continue;
        }
        moved += speed * long + further;
        // (Fast ones a little less than their speed says, as in AE.)
        turned = normalize(then(turned, vec4f(0.5 * long * spin, 1.0)));
        // What has another shape along than across does not keep to its axis.
        let diagonal = piece.lopsided.x * step.more.z * (spin.x * spin.x - spin.y * spin.y);
        spin.z += (diagonal + piece.lopsided.y * spin.x * spin.y) * STEP;
        speed += step.pull.xyz * (STEP - select(late, 0.0, off)) + push;
        spin += vec3f(spun * u.turning.xy, 0.0);
        let left = clamp(1.0 - step.pull.w * ease, 0.0, 1.0);
        speed *= left;
        spin *= left;
        off = true;
    }
    placed[n] = Place(vec4f(moved, select(0.0, 1.0, off)), turned);
}

// ---- what they look like ----

struct Corner {
    // From where the piece is.
    @location(0) at: vec2f,
    // 0: of the front, 1: of the back; which face, 0 the front, 1 a side, 2 the back; and
    // where a side faces.
    @location(1) deep: f32,
    @location(2) face: f32,
    @location(3) facing: vec2f,
}
struct Shown {
    @builtin(position) @invariant at: vec4f,
    @location(0) on: vec2f,
    @location(1) p: vec3f,
    @location(2) @interpolate(flat) normal: vec3f,
    @location(3) @interpolate(flat) face: u32,
}
fn turn(v: vec3f, by: vec4f) -> vec3f {
    return v + 2.0 * cross(by.xyz, cross(by.xyz, v) + by.w * v);
}
@vertex
fn vertex(corner: Corner, @builtin(instance_index) number: u32) -> Shown {
    let piece = pieces[number];
    let place = places[number];
    var out: Shown;
    let which = u32(u.eye.w);
    if which != 1u && (which == 3u) != (place.moved.w > 0.0) {
        out.at = vec4f(0.0, 0.0, -1.0, 1.0);
        return out;
    }
    let middle = vec3f(piece.middle, 0.5 * u.size.z);
    out.on = corner.at + piece.at;
    var p = vec3f(out.on, corner.deep * u.size.z);
    out.face = u32(corner.face);
    var normal = vec3f(corner.facing, 0.0);
    if out.face != 1u { normal = vec3f(0.0, 0.0, corner.face - 1.0); }
    if place.moved.w > 0.0 {
        p = middle + turn(p - middle, place.turned) + place.moved.xyz;
        normal = turn(normal, place.turned);
    }
    out.p = p;
    out.normal = normal;
    out.at = clip(p);
    // Where two pieces touch, the side that faces the viewer is the nearer one, by less than
    // tells two apart below. (Which of them it is would be a matter of rounding.)
    if dot(normal, p - u.eye.xyz) > 0.0 { out.at.z = 1.0 - 3e-6; }
    return out;
}
fn clip(p: vec3f) -> vec4f {
    let v = vec4f(p, 1.0);
    let seen = vec3f(dot(u.seen_x, v), dot(u.seen_y, v), dot(u.far, v));
    let ndc = (seen.xy - u.view.xy * seen.z) / u.view.zw * 2.0 - seen.z;
    var at = vec2f(ndc.x + u.aside.z * seen.z, u.aside.w * seen.z - ndc.y);
    // A corner is on one of a pixel's 256 parts each way, where a GPU puts it anyway: the
    // same one wherever the viewport is.
    let half = 0.5 * u.view.zw * u.material.w;
    let pixels = at / seen.z * half;
    if seen.z > 0.0 && all(abs(pixels) < vec2f(16384.0)) {
        at = round(pixels * 256.0) / 256.0 / half * seen.z;
    }
    // What is nearest hides the rest.
    return vec4f(at, 1.0, seen.z);
}

fn picture(which: u32, at: vec2f) -> vec4f {
    let place = u.places[which];
    var size = u.sizes[0].xy;
    if which == 1u { size = u.sizes[0].zw; }
    if which == 2u { size = u.sizes[1].xy; }
    let p = place.xy + (at / u.size.xy + 0.5) * place.zw - 0.5;
    let q = vec2i(floor(p));
    let f = p - floor(p);
    let last = vec2i(size) - 1;
    var c: array<vec4f, 4>;
    for (var i = 0; i < 4; i++) {
        let r = clamp(q + vec2i(i & 1, i >> 1), vec2i(0), last);
        switch which {
            case 0u: { c[i] = textureLoad(front_image, r, 0); }
            case 1u: { c[i] = textureLoad(side_image, r, 0); }
            default: { c[i] = textureLoad(back_image, r, 0); }
        }
    }
    return mix(mix(c[0], c[1], f.x), mix(c[2], c[3], f.x), f.y);
}
fn look(v: Shown) -> vec4f {
    // Where the middle of the pixel is on it, wherever the picture was moved.
    let on = v.on + dpdx(v.on) * u.aside.x + dpdy(v.on) * u.aside.y;
    let mode = u.modes[v.face];
    var c = vec4f(1.0);
    if mode % 3u != 1u { c = picture(v.face, clamp(on, -0.5 * u.size.xy, 0.5 * u.size.xy)); }
    if mode % 3u != 2u { c = vec4f(c.rgb * u.color.rgb, c.a); }
    if mode > 3u { c *= u.color.a; }
    if c.a <= 0.0 { discard; }
    // As Card Wipe's: a highlight is what the piece mirrors towards the viewer.
    let to_eye = normalize(u.eye.xyz - v.p);
    let facing = faceForward(v.normal, -to_eye, v.normal);
    let to_light = normalize(u.light.xyz - select(v.p, vec3f(0.0), u.light.w == 1.0) - vec3f(0.0, 0.0, 1e-4));
    let toward = dot(to_light, facing);
    let mirrored = max(dot(2.0 * toward * facing - to_light, to_eye), 0.0);
    let sharp = u.material.z;
    let shine = (1.0 + 0.02 * sharp) * pow(max(mirrored, 1e-5), sharp) * u.material.y;
    let scattered = u.light_color.rgb * max(0.0, toward) * u.material.x;
    return vec4f(c.rgb * (u.light_color.w + scattered) + c.a * u.light_color.rgb * shine, c.a);
}
@fragment
fn nearest(v: Shown) -> @location(0) vec4f {
    return look(v);
}
struct Part {
    @location(0) color: vec4f,
    @builtin(sample_mask) samples: u32,
}
// Where the four samples of a pixel are, from its middle (the same on every device).
const SAMPLES = array<vec2f, 4>(vec2f(-0.125, -0.375), vec2f(0.375, -0.125), vec2f(-0.375, 0.125), vec2f(0.125, 0.375));
@fragment
fn behind(v: Shown) -> Part {
    // (How near it is changes evenly from pixel to pixel.)
    let slope = vec2f(dpdx(v.at.z), dpdy(v.at.z));
    let c = look(v);
    var samples = 0u;
    for (var i = 0u; i < 4u; i++) {
        let near = v.at.z + dot(slope, SAMPLES[i]);
        // (A hair less: it may be the very same one.)
        if near < 0.99999 * textureLoad(before, vec2i(v.at.xy), i) { samples |= 1u << i; }
    }
    if samples == 0u { discard; }
    return Part(c, samples);
}
@fragment
fn wire(v: Shown) -> @location(0) vec4f {
    return vec4f(vec3f(select(1.0 / 3.0, 0.75, v.face == 0u)), 1.0);
}

// How far a force reaches: a ball of four circles through its front and back, and a fifth
// around it. Each has GUIDE sides.
const GUIDE = 32u;
struct Guide {
    @builtin(position) at: vec4f,
    @location(0) @interpolate(flat) around: u32,
}
@vertex
fn guide(@builtin(vertex_index) i: u32, @builtin(instance_index) f: u32) -> Guide {
    let circle = i / (2u * GUIDE);
    let side = (i / 2u) % GUIDE + (i & 1u);
    let angle = 6.2831853 * f32(side) / f32(GUIDE);
    let force = u.forces[f];
    var out: Guide;
    if circle == 4u {
        out.around = 1u;
        out.at = clip(force.xyz + force.w * vec3f(cos(angle), sin(angle), 0.0));
    } else {
        let way = 0.78539816 * f32(circle);
        let across = force.w * cos(angle) * vec2f(cos(way), sin(way));
        out.at = clip(force.xyz + vec3f(across, force.w * sin(angle)));
    }
    return out;
}
@fragment
fn guided(v: Guide) -> @location(0) vec4f {
    return vec4f(0.0, select(0.0, 0.75, v.around == 1u), 1.0, 1.0);
}
