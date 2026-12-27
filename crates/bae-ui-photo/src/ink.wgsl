// The prints of a brush on the ink of a stroke: brush.rs in bae-photo, with the same numbers.

struct Tip {
    core: f32,
    fade: f32,
    reach: f32,
    roundness: f32,
    turn: vec2<f32>,
    pad: vec2<f32>,
    // Nothing is painted outside, at this level.
    inside: vec4<i32>,
}
struct Dab {
    at: vec2<f32>,
    radius: f32,
    flow: f32,
    most: f32,
    // Where the rim of a hard tip is; 0: it is soft.
    rim: f32,
    pad: vec2<f32>,
}
struct Job {
    // Which tile of the ink; its corner; its prints.
    slot: u32,
    fresh: u32,
    corner: vec2<i32>,
    first: u32,
    count: u32,
    pad: vec2<u32>,
}

@group(0) @binding(0) var<uniform> tip: Tip;
@group(0) @binding(1) var<storage, read> dabs: array<Dab>;
@group(0) @binding(2) var<storage, read> jobs: array<Job>;
@group(0) @binding(3) var<storage, read_write> ink: array<u32>;

// How much ink a print leaves where `p` is, from its middle.
fn part(d: Dab, p: vec2<f32>) -> f32 {
    let along = vec2<f32>(
        p.x * tip.turn.x - p.y * tip.turn.y,
        (p.x * tip.turn.y + p.y * tip.turn.x) / tip.roundness,
    );
    if d.rim > 0.0 {
        let t = clamp((RIM - (length(along) - d.rim)) / (2.0 * RIM), 0.0, 1.0);
        return t * t * (3.0 - 2.0 * t);
    }
    let r = length(along) / d.radius;
    if r >= tip.reach { return 0.0; }
    let out = max(r - tip.core, 0.0) / max(tip.fade, 1e-6);
    return exp2(max(-3.3219281 * out * out, -100.0));
}

const RIM: f32 = 0.9;

// Two pixels side by side at once: they are one word.
@compute @workgroup_size(8, 8)
fn print(@builtin(global_invocation_id) id: vec3<u32>) {
    let job = jobs[id.z];
    let word = job.slot * 32768u + id.y * 128u + id.x;
    let left = job.corner + vec2<i32>(i32(id.x) * 2, i32(id.y));
    let right = left + vec2<i32>(1, 0);
    let is_in = vec2<f32>(
        select(0.0, 1.0, all(left >= tip.inside.xy) && all(left < tip.inside.zw)),
        select(0.0, 1.0, all(right >= tip.inside.xy) && all(right < tip.inside.zw)),
    );
    var c = vec2<f32>(0.0);
    if job.fresh == 0u {
        c = unpack2x16unorm(ink[word]);
    }
    for (var n = 0u; n < job.count; n++) {
        let d = dabs[job.first + n];
        let start = vec2<f32>(left) + 0.5 - d.at;
        let parts = vec2<f32>(part(d, start), part(d, start + vec2<f32>(1.0, 0.0)));
        c += max(d.most - c, vec2<f32>(0.0)) * parts * d.flow * is_in;
    }
    ink[word] = pack2x16unorm(c);
}
