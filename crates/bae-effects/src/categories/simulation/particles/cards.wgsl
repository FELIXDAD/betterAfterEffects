// Card Dance (AE 26.2.1): the picture in cards, each moved, turned and sized by what two
// maps have at its middle. `place` works out every card; `vertex` with `nearest` and `next`
// draws which two are the nearest in every pixel; `paint` gives the pixels their colours,
// and those at an edge a share of every card in them.
struct Dance {
    // The part drawn, in pixels of the layer from its middle; the layer in its texture.
    view: vec4f,
    source: vec4f,
    // From a point in space, from the layer's middle, z going away, to where it is seen
    // from there, times how far away it is.
    seen_x: vec4f,
    seen_y: vec4f,
    far: vec4f,
    // Where it is seen from; 1 if there is a picture for the back.
    eye: vec4f,
    // Where the light is, 1 if it shines the same way everywhere; its colour and what is
    // light everywhere.
    light: vec4f,
    light_color: vec4f,
    // How much is scattered, mirrored, how sharply; pixels drawn to one of the layer.
    material: vec4f,
    size: vec2f,
    // Columns and rows.
    grid: vec2u,
    // In which order it is turned, and moved, turned and sized.
    turning: u32,
    changing: u32,
    // Where from, how much of it, and how much anyway: X, Y, Z Position, X, Y, Z Rotation,
    // X, Y Scale.
    parts: array<vec4f, 8>,
    // How large each map is and a pixel of it, 0: there is none, and the steps of a whole
    // number in it, or 0; how large the back's picture and the one drawn are. (Their
    // textures may be larger.)
    maps: array<vec4f, 2>,
    pictures: vec4f,
}
@group(0) @binding(0) var<uniform> u: Dance;
@group(0) @binding(1) var front_image: texture_2d<f32>;
@group(0) @binding(2) var back_image: texture_2d<f32>;
@group(0) @binding(3) var map1: texture_2d<f32>;
@group(0) @binding(4) var map2: texture_2d<f32>;
@group(0) @binding(5) var places: texture_storage_2d<rgba32float, write>;
// Six in a row for a card: three rows from where it is seen to the place on it, times what
// is nearer the larger it is; its middle; its two axes.
@group(0) @binding(6) var cards: texture_2d<f32>;
// The number of the card, from 1, that is nearest, and the one behind it.
@group(0) @binding(7) var first: texture_2d<f32>;
@group(0) @binding(8) var second: texture_2d<f32>;
@group(0) @binding(9) var out: texture_storage_2d<rgba16float, write>;

fn half_card() -> vec2f {
    return 0.5 * u.size / vec2f(u.grid);
}

// ---- where the cards are ----

fn texel(which: u32, at: vec2f, step: vec2i) -> vec4f {
    // (A map is as large as the layer, whatever its own size.)
    let size = u.maps[which].xy;
    let q = clamp(vec2i(floor(at * size)) + step, vec2i(0), vec2i(size) - 1);
    var c: vec4f;
    if which == 0u { c = textureLoad(map1, q, 0); } else { c = textureLoad(map2, q, 0); }
    // (As whole numbers of 255 where AE has them: a slope is many times such a step.)
    if u.maps[which].w > 0.0 { c = round(c * u.maps[which].w) / u.maps[which].w; }
    return c;
}
fn grey(c: vec4f) -> f32 {
    return dot(c.rgb, vec3f(1.0 / 3.0));
}
// What a menu for the source says there is at the middle of a card, from -1 to 1.
fn source(menu: u32, at: vec2f) -> f32 {
    if menu < 2u { return 0.0; }
    let which = (menu - 2u) / 9u;
    if which > 1u || u.maps[which].z == 0.0 { return 0.0; }
    let here = texel(which, at, vec2i(0));
    switch (menu - 2u) % 9u {
        case 0u: { return 2.0 * grey(here) - 1.0; }
        case 1u: { return 2.0 * here.r - 1.0; }
        case 2u: { return 2.0 * here.g - 1.0; }
        case 3u: { return 2.0 * here.b - 1.0; }
        case 4u: { return 2.0 * here.a - 1.0; }
        // To the pixel right of it, and to the one above it.
        case 5u: { return 50.0 * u.maps[which].z * (grey(texel(which, at, vec2i(1, 0))) - grey(here)); }
        case 6u: { return 50.0 * u.maps[which].z * (grey(texel(which, at, vec2i(0, -1))) - grey(here)); }
        // (The slopes of red are nothing in AE.)
        default: { return 0.0; }
    }
}
fn part(i: u32, at: vec2f) -> f32 {
    let p = u.parts[i];
    return p.z + p.y * source(u32(p.x), at);
}
fn turned(v: vec3f, axis: u32, sin: vec3f, cos: vec3f) -> vec3f {
    let s = sin[axis];
    let c = cos[axis];
    switch axis {
        case 0u: { return vec3f(v.x, c * v.y - s * v.z, s * v.y + c * v.z); }
        case 1u: { return vec3f(c * v.x + s * v.z, v.y, c * v.z - s * v.x); }
        default: { return vec3f(c * v.x - s * v.y, s * v.x + c * v.y, v.z); }
    }
}
// Six orders of three, as the menus have them.
fn order(menu: u32) -> vec3u {
    switch menu {
        case 2u: { return vec3u(0u, 2u, 1u); }
        case 3u: { return vec3u(1u, 0u, 2u); }
        case 4u: { return vec3u(1u, 2u, 0u); }
        case 5u: { return vec3u(2u, 0u, 1u); }
        case 6u: { return vec3u(2u, 1u, 0u); }
        default: { return vec3u(0u, 1u, 2u); }
    }
}
@compute @workgroup_size(8, 8)
fn place(@builtin(global_invocation_id) id: vec3u) {
    if any(id.xy >= u.grid) { return; }
    let at = (vec2f(id.xy) + 0.5) / vec2f(u.grid);
    // One is a fifth of the layer's width in all directions; Y goes up, Z to the viewer.
    let shift = 0.2 * u.size.x * vec3f(part(0u, at), -part(1u, at), -part(2u, at));
    let angles = radians(vec3f(part(3u, at), part(4u, at), -part(5u, at)));
    let scale = vec3f(part(6u, at), part(7u, at), 1.0);
    let sines = sin(angles);
    let cosines = cos(angles);
    let turns = order(u.turning);
    let changes = order(u.changing);
    // Its middle and its axes, a pixel long.
    var middle = vec3f(0.0);
    var x = vec3f(1.0, 0.0, 0.0);
    var y = vec3f(0.0, 1.0, 0.0);
    for (var i = 0u; i < 3u; i++) {
        // Position, Rotation, Scale.
        switch changes[i] {
            case 0u: { middle += shift; }
            case 1u: {
                for (var k = 0u; k < 3u; k++) {
                    middle = turned(middle, turns[k], sines, cosines);
                    x = turned(x, turns[k], sines, cosines);
                    y = turned(y, turns[k], sines, cosines);
                }
            }
            default: {
                middle *= scale;
                x *= scale;
                y *= scale;
            }
        }
    }
    middle += vec3f((at - 0.5) * u.size, 0.0);
    // From the place on it to where it is seen, and back.
    let a = vec3f(dot(u.seen_x.xyz, x), dot(u.seen_y.xyz, x), dot(u.far.xyz, x));
    let b = vec3f(dot(u.seen_x.xyz, y), dot(u.seen_y.xyz, y), dot(u.far.xyz, y));
    let o = vec4f(middle, 1.0);
    let c = vec3f(dot(u.seen_x, o), dot(u.seen_y, o), dot(u.far, o));
    let whole = dot(a, cross(b, c));
    // (From the side there is nothing of it.)
    let back = select(0.0, 1.0 / whole, abs(whole) > 1e-9 * max(length(a) * length(b) * length(c), 1e-9));
    let row = vec2u(id.x * 6u, id.y);
    textureStore(places, row, vec4f(cross(b, c) * back, 0.0));
    textureStore(places, row + vec2u(1u, 0u), vec4f(cross(c, a) * back, 0.0));
    textureStore(places, row + vec2u(2u, 0u), vec4f(cross(a, b) * back, 0.0));
    textureStore(places, row + vec2u(3u, 0u), vec4f(middle, 0.0));
    textureStore(places, row + vec2u(4u, 0u), vec4f(x, 0.0));
    textureStore(places, row + vec2u(5u, 0u), vec4f(y, 0.0));
}

fn cell(number: u32) -> vec2u {
    // Where cards of one plane lie on each other the lower one is on top, then the left one.
    return vec2u(number % u.grid.x, u.grid.y - 1u - number / u.grid.x);
}
fn card(of_it: vec2u, i: u32) -> vec3f {
    return textureLoad(cards, vec2u(of_it.x * 6u + i, of_it.y), 0).xyz;
}

// ---- which are the nearest ----

struct Near {
    @builtin(position) at: vec4f,
    @location(0) @interpolate(flat) number: u32,
}
fn seen(p: vec3f) -> vec3f {
    let v = vec4f(p, 1.0);
    return vec3f(dot(u.seen_x, v), dot(u.seen_y, v), dot(u.far, v));
}
@vertex
fn vertex(@builtin(vertex_index) corner: u32, @builtin(instance_index) number: u32) -> Near {
    let of_it = cell(number);
    let middle = card(of_it, 3u);
    let x = card(of_it, 4u);
    let y = card(of_it, 5u);
    let way = vec2f(f32(corner & 1u), f32(corner >> 1u)) * 2.0 - 1.0;
    let off = way * half_card();
    var p = seen(middle + x * off.x + y * off.y);
    // A pixel's half diagonal more to each side: it is asked of every pixel it touches.
    let along = vec3f(dot(u.seen_x.xyz, x), dot(u.seen_y.xyz, x), dot(u.far.xyz, x));
    let down = vec3f(dot(u.seen_x.xyz, y), dot(u.seen_y.xyz, y), dot(u.far.xyz, y));
    if p.z > 0.0 {
        let across = normalize((along.xy * p.z - p.xy * along.z) * way.x + vec2f(1e-9, 0.0));
        let upright = normalize((down.xy * p.z - p.xy * down.z) * way.y + vec2f(0.0, 1e-9));
        let slant = abs(across.x * upright.y - across.y * upright.x);
        var more = (across + upright) / max(slant, 0.25);
        if slant < 0.25 {
            // A card seen from the side is a needle.
            let side = vec2f(-across.y, across.x);
            more += side * sign(dot(side, upright) + 1e-9);
        }
        p = vec3f(p.xy + 0.75 / u.material.w * more * p.z, p.z);
    }
    let ndc = (p.xy - u.view.xy * p.z) / u.view.zw * 2.0 - p.z;
    // What is nearest hides the rest.
    return Near(vec4f(ndc.x, -ndc.y, 1.0, p.z), number);
}
struct Nearest {
    @location(0) number: vec4f,
    @builtin(frag_depth) depth: f32,
}
// The place on a card that is seen `at` pixels of the layer from its middle, and 1, times
// what is the larger the nearer it is.
fn place_on(of_it: vec2u, at: vec2f) -> vec3f {
    return vec3f(at, 1.0) * mat3x3f(card(of_it, 0u), card(of_it, 1u), card(of_it, 2u));
}
// Whether there is something of the card here, and how near it is: the same for all in one
// plane, whose order then counts.
fn there(v: Near) -> Nearest {
    let of_it = cell(v.number);
    let on = place_on(of_it, u.view.xy + v.at.xy / u.material.w);
    let half = half_card();
    let exact = on.xy / max(on.z, 1e-12);
    let off = clamp(exact, -half, half);
    let at = (vec2f(of_it) + 0.5) / vec2f(u.grid) - 0.5 + off / u.size;
    var clear = false;
    if faces_away(of_it, off) {
        clear = u.eye.w == 0.0 || back_at(at).a <= 0.0;
    } else {
        clear = front_at(at).a <= 0.0;
    }
    if clear { discard; }
    var depth = bitcast<f32>((bitcast<u32>(v.at.z) + 256u) & 0xfffffe00u);
    // The one that is in the middle of the pixel goes before those that only touch it.
    if any(abs(exact) > half) { depth *= 0.999; }
    return Nearest(vec4f(f32(v.number + 1u), 0.0, 0.0, 0.0), depth);
}
@fragment
fn nearest(v: Near) -> Nearest {
    return there(v);
}
@fragment
fn next(v: Near) -> Nearest {
    if textureLoad(first, vec2i(v.at.xy), 0).r == f32(v.number + 1u) { discard; }
    return there(v);
}

// ---- what they look like ----

fn front_at(at: vec2f) -> vec4f {
    let p = u.source.xy + (at + 0.5) * u.size * u.material.w - 0.5;
    let q = vec2i(floor(p));
    let f = p - floor(p);
    let last = vec2i(u.source.zw) - 1;
    let a = textureLoad(front_image, clamp(q, vec2i(0), last), 0);
    let b = textureLoad(front_image, clamp(q + vec2i(1, 0), vec2i(0), last), 0);
    let c = textureLoad(front_image, clamp(q + vec2i(0, 1), vec2i(0), last), 0);
    let d = textureLoad(front_image, clamp(q + vec2i(1, 1), vec2i(0), last), 0);
    return mix(mix(a, b, f.x), mix(c, d, f.x), f.y);
}
fn back_at(at: vec2f) -> vec4f {
    let size = u.pictures.xy;
    let p = (at + 0.5) * size - 0.5;
    let q = vec2i(floor(p));
    let f = p - floor(p);
    let last = vec2i(size) - 1;
    let a = textureLoad(back_image, clamp(q, vec2i(0), last), 0);
    let b = textureLoad(back_image, clamp(q + vec2i(1, 0), vec2i(0), last), 0);
    let c = textureLoad(back_image, clamp(q + vec2i(0, 1), vec2i(0), last), 0);
    let d = textureLoad(back_image, clamp(q + vec2i(1, 1), vec2i(0), last), 0);
    return mix(mix(a, b, f.x), mix(c, d, f.x), f.y);
}
fn faces_away(of_it: vec2u, off: vec2f) -> bool {
    let x = card(of_it, 4u);
    let y = card(of_it, 5u);
    let p = card(of_it, 3u) + x * off.x + y * off.y;
    return dot(cross(x, y), u.eye.xyz - p) > 0.0;
}
fn lit(of_it: vec2u, place: vec2f) -> vec4f {
    // (Half a pixel inside: nothing of the next card.)
    let margin = max(half_card() - 0.5, vec2f(0.0));
    let off = clamp(place, -margin, margin);
    let at = (vec2f(of_it) + 0.5) / vec2f(u.grid) - 0.5 + off / u.size;
    let x = card(of_it, 4u);
    let y = card(of_it, 5u);
    let p = card(of_it, 3u) + x * off.x + y * off.y;
    let away = faces_away(of_it, off);
    var c: vec4f;
    if away {
        if u.eye.w == 0.0 { return vec4f(0.0); }
        c = back_at(at);
    } else {
        c = front_at(at);
    }
    // As Card Wipe's: a highlight is what the card mirrors towards the viewer.
    let normal = normalize(cross(x, y) + vec3f(0.0, 0.0, 1e-20));
    let facing = select(-normal, normal, away);
    let to_light = normalize(u.light.xyz - select(p, vec3f(0.0), u.light.w == 1.0) - vec3f(0.0, 0.0, 1e-4));
    let to_eye = normalize(u.eye.xyz - p);
    let toward = dot(to_light, facing);
    let mirrored = max(dot(2.0 * toward * facing - to_light, to_eye), 0.0);
    let sharp = u.material.z;
    let shine = (1.0 + 0.02 * sharp) * pow(max(mirrored, 1e-5), sharp) * u.material.y;
    let scattered = u.light_color.rgb * max(0.0, toward) * u.material.x;
    return vec4f(c.rgb * (u.light_color.w + scattered) + c.a * u.light_color.rgb * shine, c.a);
}

const MOST = 6u;
// What is opaque: after a few blends of half floats that is a step or two below 1.
const WHOLE = 0.9985;
@compute @workgroup_size(8, 8)
fn paint(@builtin(global_invocation_id) id: vec3u) {
    let last = vec2i(u.pictures.zw) - 1;
    if any(vec2i(id.xy) > last) { return; }
    let q = vec2i(id.xy);
    // The cards that may be in this pixel: those here and around it.
    var numbers: array<u32, MOST>;
    var count = 0u;
    for (var i = 0u; i < 18u; i++) {
        // (Its own first. Where four corners meet, the two that are the nearest around may
        // be of the same two cards.)
        let k = (i + 4u) % 9u;
        let r = q + vec2i(i32(k % 3u), i32(k / 3u)) - 1;
        if any(r < vec2i(0)) || any(r > last) { continue; }
        var number = 0.0;
        if i < 9u {
            number = textureLoad(first, r, 0).r;
        } else {
            number = textureLoad(second, r, 0).r;
        }
        let n = u32(number);
        if n == 0u || count == MOST { continue; }
        var known = false;
        for (var k = 0u; k < count; k++) { known = known || numbers[k] == n; }
        if !known {
            numbers[count] = n;
            count++;
        }
    }
    let s = u.view.xy + (vec2f(id.xy) + 0.5) / u.material.w;
    let half = half_card();
    // Of each one in it: where it is, how that changes to the right and down, its colour.
    // The nearest first.
    var here: array<vec3f, MOST>;
    var right: array<vec3f, MOST>;
    var below: array<vec3f, MOST>;
    var colors: array<vec4f, MOST>;
    var ids: array<u32, MOST>;
    var wholes: array<bool, MOST>;
    var found = 0u;
    for (var i = 0u; i < count; i++) {
        let of_it = cell(numbers[i] - 1u);
        let rows = mat3x3f(card(of_it, 0u), card(of_it, 1u), card(of_it, 2u));
        let v = place_on(of_it, s);
        let dx = vec3f(rows[0].x, rows[1].x, rows[2].x) / u.material.w;
        let dy = vec3f(rows[0].y, rows[1].y, rows[2].y) / u.material.w;
        let reach = 0.5 * (abs(dx) + abs(dy));
        // Nothing of it in the pixel.
        if v.z + reach.z <= 0.0 || any(abs(v.xy) - reach.xy > half * (v.z + reach.z)) { continue; }
        let whole = v.z > reach.z && all(abs(v.xy) + reach.xy <= half * (v.z - reach.z));
        let c = lit(of_it, v.xy / max(v.z, 1e-12));
        if c.a <= 0.0 { continue; }
        // In its place among them; of those in one plane the first drawn is on top.
        var k = found;
        while k > 0u {
            let other = here[k - 1u].z;
            let same = abs(v.z - other) <= 1e-4 * abs(other);
            let later = numbers[i] > ids[k - 1u];
            let further = v.z < other;
            if select(further, later, same) { break; }
            here[k] = here[k - 1u];
            right[k] = right[k - 1u];
            below[k] = below[k - 1u];
            colors[k] = colors[k - 1u];
            ids[k] = ids[k - 1u];
            wholes[k] = wholes[k - 1u];
            k--;
        }
        here[k] = v;
        right[k] = dx;
        below[k] = dy;
        colors[k] = c;
        ids[k] = numbers[i];
        wholes[k] = whole;
        found++;
    }
    // How many of them count, and whether one has an edge here.
    var edges = false;
    for (var k = 0u; k < found; k++) {
        edges = edges || !wholes[k];
        if wholes[k] && colors[k].a >= WHOLE { found = k + 1u; }
    }
    var sum = vec4f(0.0);
    if !edges {
        for (var k = 0u; k < found; k++) { sum += (1.0 - sum.a) * colors[k]; }
    } else {
        // As many parts of the pixel as in AE. (What is right between two cards is on one of
        // them, however it is rounded.)
        let side = half + 0.001;
        for (var i = 0u; i < 64u; i++) {
            let at = (vec2f(f32(i & 7u), f32(i >> 3u)) + 0.5) / 8.0 - 0.5;
            var part = vec4f(0.0);
            for (var k = 0u; k < found; k++) {
                let v = here[k] + right[k] * at.x + below[k] * at.y;
                if v.z <= 0.0 || any(abs(v.xy) > side * v.z) { continue; }
                part += (1.0 - part.a) * colors[k];
                if part.a >= WHOLE { break; }
            }
            sum += part;
        }
        sum /= 64.0;
    }
    textureStore(out, id.xy, sum);
}
