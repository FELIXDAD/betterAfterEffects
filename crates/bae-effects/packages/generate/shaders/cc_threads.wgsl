// CC Threads (AE 26.2.1): threads both ways, each over and then under as many as
// Overlaps says, one further along in every row.

fn thread_noise(at: vec3i) -> f32 {
    let q = bitcast<vec3u>(at);
    var v = (q.x * 0x9e3779b9u) ^ (q.y * 0x85ebca6bu) ^ (q.z * 0x27d4eb2fu);
    for (var i = 0; i < 2; i++) { v = (v ^ (v >> 16u)) * 0x7feb352du; }
    return f32(v >> 8u) / 16777216.0;
}

// How light a thread is: darker to where it goes under the others, over the way from one
// to the next. `at`: along it, from where it came up, in cells; `which`: the way it goes.
fn thread_light(at: f32, over: bool, place: vec2f, which: i32) -> f32 {
    let run = f32(max(1, params.overlaps));
    let shadow = params.shadowing * 0.01;
    let near = saturate(min(at, run - at) / min(1.0, 0.5 * run));
    let light = select(1.0 - shadow, 1.0 - shadow * pow(1.0 - near, 3.0), over);
    // Every line of pixels has a grain of its own, from one knot to the next in ten.
    let along = place.x * 0.1;
    let knot = vec3i(i32(floor(along)), i32(floor(place.y)), which);
    let grain = mix(thread_noise(knot), thread_noise(knot + vec3i(1, 0, 0)), fract(along));
    return light * (1.0 - params.texture * 0.01 * grain * grain);
}

fn cc_threads(c: vec4f, px: BaePixel) -> vec4f {
    let angle = radians(params.direction);
    let way = vec2f(cos(angle), sin(angle));
    let scale = frame.downsample;
    // (A pixel is at its corner here, as in AE.)
    let d = (vec2f(px.pos) + 0.5 - params.center) / scale - 0.5;
    let place = vec2f(dot(d, way), dot(d, vec2f(-way.y, way.x)));
    let pitch = max(vec2f(1.0), vec2f(params.width, params.height));
    let q = place / pitch;
    let cell = vec2i(floor(q));
    let run = max(1, params.overlaps);
    // Where in the pattern: across it is over in the first half, down in the second.
    let start = select(0, run + 1, (run & 1) == 1);
    let phase = (((cell.x + cell.y + start) % (2 * run)) + 2 * run) % (2 * run);
    let across_over = phase < run;
    let part = fract(q);
    let half_wide = 0.005 * params.coverage * pitch - abs(part - 0.5) * pitch;
    // x: the thread that goes down, y: the one that goes across.
    let there = saturate(half_wide * scale);
    let down = thread_light(f32(phase - run) + part.y, !across_over, place.yx, 0);
    let across = thread_light(f32(phase) + part.x, across_over, place, 1);
    let over = select(vec2f(there.x, down), vec2f(there.y, across), across_over);
    let under = select(vec2f(there.y, across), vec2f(there.x, down), across_over);
    let a = over.x + under.x * (1.0 - over.x);
    let light = over.x * over.y + (1.0 - over.x) * under.x * under.y;
    return vec4f(bae_input_straight(c).rgb * light, a) * vec4f(vec3f(c.a), c.a);
}
